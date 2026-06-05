use std::collections::BTreeSet;

use crate::board::{Board, Cell};
use crate::object::{
    Complement, ConditionPredicate, Connector, Modifier, Noun, NounPhrase, ObjectClass,
    ObjectTable, Predicate, Property, Rule, RuleCondition, Rules, Word,
};

pub const RULE_DERIVATION_LIMIT: usize = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleDerivationError {
    InfiniteLoop { iterations: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WordAt {
    word: Word,
    x: usize,
    y: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cursor {
    x: usize,
    y: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SubjectParse {
    subjects: Vec<NounPhrase>,
    conditions: Vec<RuleCondition>,
    cursor: Cursor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PredicateParse {
    pairs: Vec<(Predicate, ComplementPhrase)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ComplementPhrase {
    complement: Complement,
    negated: bool,
}

pub fn derive_rules(board: &Board, table: &mut ObjectTable) -> Rules {
    try_derive_rules(board, table).unwrap_or_else(|_| inherent_rules_only(table))
}

pub fn try_derive_rules(
    board: &Board,
    table: &mut ObjectTable,
) -> Result<Rules, RuleDerivationError> {
    let mut rules = inherent_rules_only(table);

    for _ in 0..RULE_DERIVATION_LIMIT {
        let mut next = inherent_rules_only(table);
        let newly_found = scan_rules_once(board, table, &rules);
        next.merge_from(&newly_found);

        if next == rules {
            return Ok(rules);
        }

        rules = next;
    }

    Err(RuleDerivationError::InfiniteLoop {
        iterations: RULE_DERIVATION_LIMIT,
    })
}

pub fn inherent_rules_only(table: &ObjectTable) -> Rules {
    let mut rules = Rules::new();

    rules.add(
        Noun::Class(ObjectClass::Text),
        Predicate::Is,
        Complement::Property(Property::Push),
    );

    if let Some(level_id) = table.id_of("Level") {
        rules.add(
            Noun::Object(level_id),
            Predicate::Is,
            Complement::Property(Property::Stop),
        );
    }

    if let Some(cursor_id) = table.id_of("Cursor") {
        rules.add(
            Noun::Object(cursor_id),
            Predicate::Is,
            Complement::Property(Property::Select),
        );
    }

    if let Some(line_id) = table.id_of("Line") {
        rules.add(
            Noun::Object(line_id),
            Predicate::Is,
            Complement::Property(Property::Path),
        );
    }

    rules
}

fn scan_rules_once(board: &Board, table: &mut ObjectTable, current_rules: &Rules) -> Rules {
    let mut found = Rules::new();

    for y in 0..board.height {
        for x in 0..board.width {
            scan_rule_at(board, table, current_rules, &mut found, x, y, 1, 0);
            scan_rule_at(board, table, current_rules, &mut found, x, y, 0, 1);
        }
    }

    found
}

fn scan_rule_at(
    board: &Board,
    table: &mut ObjectTable,
    current_rules: &Rules,
    found: &mut Rules,
    x: usize,
    y: usize,
    dx: usize,
    dy: usize,
) {
    if has_prefix_word(board, table, current_rules, x, y, dx, dy) {
        return;
    }

    let words = words_from(board, table, current_rules, x, y, dx, dy);

    if words.is_empty() {
        return;
    }

    for subject_parse in parse_subjects(&words, Cursor { x, y }, dx, dy) {
        for predicate_parse in
            parse_predicate_complement_chain(&words, subject_parse.cursor, dx, dy)
        {
            for subject in &subject_parse.subjects {
                for (predicate, complement) in &predicate_parse.pairs {
                    let mut rule = Rule::new(subject.noun, *predicate, complement.complement);
                    rule.subject_negated = subject.negated;
                    rule.conditions = subject_parse.conditions.clone();
                    rule.complement_negated = complement.negated;
                    found.add_rule(rule);
                }
            }
        }
    }
}

fn has_prefix_word(
    board: &Board,
    table: &mut ObjectTable,
    current_rules: &Rules,
    x: usize,
    y: usize,
    dx: usize,
    dy: usize,
) -> bool {
    let Some(prev_x) = x.checked_sub(dx) else {
        return false;
    };
    let Some(prev_y) = y.checked_sub(dy) else {
        return false;
    };

    let Some(cell) = board.get(prev_x, prev_y) else {
        return false;
    };

    words_in_cell(cell, table, current_rules)
        .iter()
        .any(|word| {
            matches!(
                word,
                Word::Modifier(_) | Word::Connector(_) | Word::ConditionPredicate(_)
            )
        })
}

fn words_from(
    board: &Board,
    table: &mut ObjectTable,
    current_rules: &Rules,
    x: usize,
    y: usize,
    dx: usize,
    dy: usize,
) -> Vec<WordAt> {
    let mut words = Vec::new();
    let mut cursor = Cursor { x, y };

    while let Some(cell) = board.get(cursor.x, cursor.y) {
        let cell_words = words_in_cell(cell, table, current_rules);

        if !cell_words.is_empty() {
            for word in cell_words {
                words.push(WordAt {
                    word,
                    x: cursor.x,
                    y: cursor.y,
                });
            }
        }

        let Some(next) = advance(board, cursor, dx, dy) else {
            break;
        };

        cursor = next;
    }

    words
}

fn parse_subjects(words: &[WordAt], start: Cursor, dx: usize, dy: usize) -> Vec<SubjectParse> {
    let mut parses = Vec::new();

    let (subject_negated, cursor) = consume_not_prefix(words, start, dx, dy);
    let subjects = parse_noun_list(words, cursor, subject_negated, dx, dy);

    for (subject, after_subject) in subjects {
        for (conditions, cursor) in parse_conditions(words, after_subject, dx, dy) {
            parses.push(SubjectParse {
                subjects: subject.clone(),
                conditions,
                cursor,
            });
        }
    }

    parses
}

fn parse_conditions(
    words: &[WordAt],
    start: Cursor,
    dx: usize,
    dy: usize,
) -> Vec<(Vec<RuleCondition>, Cursor)> {
    let mut conditions = Vec::new();
    let mut cursor = start;

    loop {
        let Some((next, after_next)) = parse_single_condition(words, cursor, dx, dy) else {
            break;
        };

        conditions.push(next);
        cursor = after_next;

        let Some(Word::Connector(Connector::And)) = word_at(words, cursor) else {
            break;
        };

        let after_and = advance_unbounded(cursor, dx, dy);
        if parse_single_condition(words, after_and, dx, dy).is_none() {
            break;
        }

        cursor = after_and;
    }

    vec![(conditions, cursor)]
}

fn parse_single_condition(
    words: &[WordAt],
    start: Cursor,
    dx: usize,
    dy: usize,
) -> Option<(RuleCondition, Cursor)> {
    let (condition_negated, cursor) = consume_not_prefix(words, start, dx, dy);
    let Word::ConditionPredicate(predicate) = word_at(words, cursor)? else {
        return None;
    };

    let target_start = advance_unbounded(cursor, dx, dy);
    let (target_negated, target_cursor) = consume_not_prefix(words, target_start, dx, dy);
    let Word::Noun(noun) = word_at(words, target_cursor)? else {
        return None;
    };

    Some((
        match predicate {
            ConditionPredicate::On => RuleCondition::On {
                condition_negated,
                target: NounPhrase {
                    noun,
                    negated: target_negated,
                },
            },
            ConditionPredicate::Facing => RuleCondition::Facing {
                condition_negated,
                target: NounPhrase {
                    noun,
                    negated: target_negated,
                },
            },
        },
        advance_unbounded(target_cursor, dx, dy),
    ))
}

fn parse_predicate_complement_chain(
    words: &[WordAt],
    start: Cursor,
    dx: usize,
    dy: usize,
) -> Vec<PredicateParse> {
    let mut results = Vec::new();
    let Some(Word::Predicate(mut predicate)) = word_at(words, start) else {
        return results;
    };

    let mut cursor = advance_unbounded(start, dx, dy);
    let mut pairs = Vec::new();

    let (negated, atom_cursor) = consume_not_prefix(words, cursor, dx, dy);
    let Some(first) = parse_complement_atom(words, atom_cursor, negated) else {
        return results;
    };

    pairs.push((predicate, first));
    cursor = advance_unbounded(atom_cursor, dx, dy);

    loop {
        let mut has_and = false;
        while matches!(
            word_at(words, cursor),
            Some(Word::Connector(Connector::And))
        ) {
            has_and = true;
            cursor = advance_unbounded(cursor, dx, dy);
        }

        if !has_and {
            break;
        }

        let mut complement_start = cursor;
        if let Some(Word::Predicate(next_predicate)) = word_at(words, complement_start) {
            predicate = next_predicate;
            complement_start = advance_unbounded(complement_start, dx, dy);
        }

        let (negated, atom_cursor) = consume_not_prefix(words, complement_start, dx, dy);
        let Some(next) = parse_complement_atom(words, atom_cursor, negated) else {
            break;
        };

        pairs.push((predicate, next));
        cursor = advance_unbounded(atom_cursor, dx, dy);
    }

    results.push(PredicateParse { pairs });
    results
}

fn parse_noun_list(
    words: &[WordAt],
    start: Cursor,
    negated: bool,
    dx: usize,
    dy: usize,
) -> Vec<(Vec<NounPhrase>, Cursor)> {
    let Some(Word::Noun(noun)) = word_at(words, start) else {
        return Vec::new();
    };

    let mut nouns = vec![NounPhrase { noun, negated }];
    let mut cursor = advance_unbounded(start, dx, dy);

    loop {
        let Some(Word::Connector(Connector::And)) = word_at(words, cursor) else {
            break;
        };

        let after_and = advance_unbounded(cursor, dx, dy);
        let (negated, noun_cursor) = consume_not_prefix(words, after_and, dx, dy);
        let Some(Word::Noun(noun)) = word_at(words, noun_cursor) else {
            break;
        };

        nouns.push(NounPhrase { noun, negated });
        cursor = advance_unbounded(noun_cursor, dx, dy);
    }

    vec![(nouns, cursor)]
}

fn parse_complement_atom(
    words: &[WordAt],
    cursor: Cursor,
    negated: bool,
) -> Option<ComplementPhrase> {
    let complement = match word_at(words, cursor)? {
        Word::Noun(noun) => Complement::Noun(noun),
        Word::Property(property) => Complement::Property(property),
        Word::Predicate(_)
        | Word::Modifier(_)
        | Word::ConditionPredicate(_)
        | Word::Connector(_) => return None,
    };

    Some(ComplementPhrase {
        complement,
        negated,
    })
}

fn consume_not_prefix(words: &[WordAt], start: Cursor, dx: usize, dy: usize) -> (bool, Cursor) {
    let mut negated = false;
    let mut cursor = start;

    while matches!(word_at(words, cursor), Some(Word::Modifier(Modifier::Not))) {
        negated = !negated;
        cursor = advance_unbounded(cursor, dx, dy);
    }

    (negated, cursor)
}

fn word_at(words: &[WordAt], cursor: Cursor) -> Option<Word> {
    words
        .iter()
        .filter(|word| word.x == cursor.x && word.y == cursor.y)
        .map(|word| word.word)
        .next()
}

fn advance(board: &Board, cursor: Cursor, dx: usize, dy: usize) -> Option<Cursor> {
    let x = cursor.x.checked_add(dx)?;
    let y = cursor.y.checked_add(dy)?;
    board.index(x, y)?;
    Some(Cursor { x, y })
}

fn advance_unbounded(cursor: Cursor, dx: usize, dy: usize) -> Cursor {
    Cursor {
        x: cursor.x.saturating_add(dx),
        y: cursor.y.saturating_add(dy),
    }
}

fn words_in_cell(cell: &Cell, table: &mut ObjectTable, current_rules: &Rules) -> BTreeSet<Word> {
    let mut words = BTreeSet::new();

    for placed in &cell.objects {
        let object = placed.id;
        // 第一种：text_ 对象的固有文字含义。
        //
        // text_Flag -> Flag
        // text_Is   -> Is
        // text_Win  -> Win
        if let Some(word) = table.inherent_text_word_or_insert(object) {
            words.insert(word);
        }

        // 第二种：对象具有 Word 属性后，它本体也能作为文字参与解析。
        //
        // 如果 Flag Is Word，那么：
        //
        // Flag -> Flag
        //
        // 等价于把 Flag 本体当成 text_Flag。
        if current_rules.object_has_property(table, object, Property::Word) {
            if let Some(word) = table.word_property_word_or_insert(object) {
                words.insert(word);
            }
        }
    }

    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{Rule, default_object_table};

    fn simple_rule(noun: Noun, predicate: Predicate, complement: Complement) -> Rule {
        Rule::new(noun, predicate, complement)
    }

    #[test]
    fn text_is_push_is_an_inherent_rule() {
        let mut table = default_object_table();
        let rules = derive_rules(&Board::new(3, 3), &mut table);
        let text_baba = table.id_of("text_Baba").unwrap();

        assert!(rules.class_has_property(ObjectClass::Text, Property::Push));
        assert!(rules.object_has_property(&table, text_baba, Property::Push));
        assert_eq!(
            rules.rule_count(simple_rule(
                Noun::Class(ObjectClass::Text),
                Predicate::Is,
                Complement::Property(Property::Push),
            )),
            1
        );
    }

    #[test]
    fn cursor_is_select_is_an_inherent_rule() {
        let mut table = default_object_table();
        let rules = derive_rules(&Board::new(3, 3), &mut table);
        let cursor = table.id_of("Cursor").unwrap();

        assert!(rules.object_has_property(&table, cursor, Property::Select));
    }

    #[test]
    fn line_is_path_is_an_inherent_rule() {
        let mut table = default_object_table();
        let rules = derive_rules(&Board::new(3, 3), &mut table);
        let line = table.id_of("Line").unwrap();

        assert!(rules.object_has_property(&table, line, Property::Path));
    }

    #[test]
    fn level_is_noun_rule_is_derived() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tLevel | tIs | tBaba | .. |,
        };
        let level = table.id_of("Level").unwrap();
        let baba = table.id_of("Baba").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert_eq!(
            rules.rule_count(simple_rule(
                Noun::Object(level),
                Predicate::Is,
                Complement::Noun(Noun::Object(baba)),
            )),
            1
        );
    }

    #[test]
    fn duplicate_rule_occurrences_are_counted() {
        let mut table = default_object_table();

        let baba = table.id_of("Baba").unwrap();
        let text_baba = table.id_of("text_Baba").unwrap();
        let text_is = table.id_of("text_Is").unwrap();
        let text_you = table.id_of("text_You").unwrap();

        let mut board = Board::new(3, 2);

        board.add(0, 0, text_baba);
        board.add(1, 0, text_is);
        board.add(2, 0, text_you);

        board.add(0, 1, text_baba);
        board.add(1, 1, text_is);
        board.add(2, 1, text_you);

        let rules = derive_rules(&board, &mut table);

        assert_eq!(
            rules.rule_count(simple_rule(
                Noun::Object(baba),
                Predicate::Is,
                Complement::Property(Property::You),
            )),
            2
        );
    }

    #[test]
    fn vertical_rules_are_derived() {
        let mut table = default_object_table();

        let flag = table.id_of("Flag").unwrap();
        let text_flag = table.id_of("text_Flag").unwrap();
        let text_is = table.id_of("text_Is").unwrap();
        let text_win = table.id_of("text_Win").unwrap();

        let mut board = Board::new(2, 3);

        board.add(1, 0, text_flag);
        board.add(1, 1, text_is);
        board.add(1, 2, text_win);

        let rules = derive_rules(&board, &mut table);

        assert_eq!(
            rules.rule_count(simple_rule(
                Noun::Object(flag),
                Predicate::Is,
                Complement::Property(Property::Win),
            )),
            1
        );
    }

    #[test]
    fn unknown_words_become_noun_complements() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let text_baba = table.id_of("text_Baba").unwrap();
        let text_is = table.id_of("text_Is").unwrap();
        let text_rock = table.insert_text_word("Rock");

        let mut board = Board::new(3, 1);

        board.add(0, 0, text_baba);
        board.add(1, 0, text_is);
        board.add(2, 0, text_rock);

        let rules = derive_rules(&board, &mut table);
        let rock = table.id_of("Rock").unwrap();

        assert_eq!(
            rules.rule_count(simple_rule(
                Noun::Object(baba),
                Predicate::Is,
                Complement::Noun(Noun::Object(rock)),
            )),
            1
        );
    }

    #[test]
    fn text_prefix_is_stripped_once() {
        let mut table = ObjectTable::new();

        let text_flag = table.insert_text_word("Flag");
        let text_text_flag = table.insert_text_word("text_Flag");

        assert_eq!(
            table.inherent_text_word(text_text_flag),
            Some(Word::Noun(Noun::Object(text_flag)))
        );
    }

    #[test]
    fn recursive_text_prefix_targets_the_next_text_object() {
        let mut table = default_object_table();
        let text_is = table.id_of("text_Is").unwrap();
        let text_text_is = table.insert_text_word("text_Is");
        let text_you = table.id_of("text_You").unwrap();

        let mut board = Board::new(3, 1);

        board.add(0, 0, text_text_is);
        board.add(1, 0, text_is);
        board.add(2, 0, text_you);

        let rules = derive_rules(&board, &mut table);

        assert!(rules.object_has_property(&table, text_is, Property::You));
    }

    #[test]
    fn draw_map_with_high_order_text_rules_is_derived() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |..|,
            |.|.|tIs|..|,
            |.|ttIs|tIs|tYou|..|,
            |.|.|Flag|..|,
            ..,
            |tFlag|tIs|tWin|..|,
        };
        let text_is = table.id_of("text_Is").unwrap();
        let flag = table.id_of("Flag").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert!(rules.object_has_property(&table, text_is, Property::You));
        assert!(rules.object_has_property(&table, flag, Property::Win));
    }

    #[test]
    fn word_property_rules_are_derived_to_fixed_point() {
        let mut table = default_object_table();

        let flag = table.id_of("Flag").unwrap();
        let text_flag = table.id_of("text_Flag").unwrap();
        let text_is = table.id_of("text_Is").unwrap();
        let text_word = table.id_of("text_Word").unwrap();
        let text_win = table.id_of("text_Win").unwrap();

        let mut board = Board::new(5, 2);

        board.add(0, 0, text_flag);
        board.add(1, 0, text_is);
        board.add(2, 0, text_word);

        board.add(0, 1, flag);
        board.add(1, 1, text_is);
        board.add(2, 1, text_win);

        let rules = derive_rules(&board, &mut table);

        assert!(rules.object_has_property(&table, flag, Property::Word));
        assert!(rules.object_has_property(&table, flag, Property::Win));
    }

    #[test]
    fn word_property_cycle_reports_infinite_loop() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | ttRock | tIs | tWord | .. |,
            | tRock | tIs | tNot | tWord |,
        };

        assert_eq!(
            try_derive_rules(&board, &mut table),
            Err(RuleDerivationError::InfiniteLoop {
                iterations: RULE_DERIVATION_LIMIT,
            })
        );
    }

    #[test]
    fn text_is_word_is_recorded_but_does_not_apply_to_text_objects() {
        let mut table = default_object_table();

        let text_text = table.id_of("text_Text").unwrap();
        let text_is = table.id_of("text_Is").unwrap();
        let text_word = table.id_of("text_Word").unwrap();

        let mut board = Board::new(3, 1);

        board.add(0, 0, text_text);
        board.add(1, 0, text_is);
        board.add(2, 0, text_word);

        let rules = derive_rules(&board, &mut table);

        assert_eq!(
            rules.rule_count(simple_rule(
                Noun::Class(ObjectClass::Text),
                Predicate::Is,
                Complement::Property(Property::Word),
            )),
            1
        );
        assert!(!rules.object_has_property(&table, text_is, Property::Word));
    }

    #[test]
    fn even_not_subject_is_not_negated() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |tNot|tNot|tNot|tNot|tNot|tNot|tBaba|tIs|tWin|..|,
        };
        let baba = table.id_of("Baba").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert!(rules.object_has_property(&table, baba, Property::Win));
    }

    #[test]
    fn odd_not_subject_applies_to_other_objects() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |tNot|tBaba|tIs|tWin|..|,
        };
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert!(!rules.object_has_property(&table, baba, Property::Win));
        assert!(rules.object_has_property(&table, flag, Property::Win));
    }

    #[test]
    fn not_noun_subject_does_not_apply_to_text_objects() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |tNot|tBaba|tIs|tYou|..|,
        };
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();
        let text_flag = table.id_of("text_Flag").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert!(!rules.object_has_property(&table, baba, Property::You));
        assert!(rules.object_has_property(&table, flag, Property::You));
        assert!(!rules.object_has_property(&table, text_flag, Property::You));
    }

    #[test]
    fn all_subject_excludes_text_and_level() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |tAll|tIs|tYou|..|,
        };
        let flag = table.id_of("Flag").unwrap();
        let text_flag = table.id_of("text_Flag").unwrap();
        let level = table.id_of("Level").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert!(rules.object_has_property(&table, flag, Property::You));
        assert!(!rules.object_has_property(&table, text_flag, Property::You));
        assert!(!rules.object_has_property(&table, level, Property::You));
    }

    #[test]
    fn not_all_subject_applies_to_text_and_empty_only() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |tNot|tAll|tIs|tYou|..|,
        };
        let flag = table.id_of("Flag").unwrap();
        let text_flag = table.id_of("text_Flag").unwrap();
        let level = table.id_of("Level").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert!(!rules.object_has_property(&table, flag, Property::You));
        assert!(rules.object_has_property(&table, text_flag, Property::You));
        assert!(!rules.object_has_property(&table, level, Property::You));
        assert!(rules.empty_has_property(Property::You));
    }

    #[test]
    fn empty_subject_applies_to_empty_only() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |tEmpty|tIs|tWin|..|,
        };
        let flag = table.id_of("Flag").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert!(rules.empty_has_property(Property::Win));
        assert!(!rules.object_has_property(&table, flag, Property::Win));
    }

    #[test]
    fn not_complement_cancels_positive_property() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |tBaba|tIs|tWin|..|,
            |tBaba|tIs|tNot|tWin|..|,
        };
        let baba = table.id_of("Baba").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert!(!rules.object_has_property(&table, baba, Property::Win));
    }

    #[test]
    fn even_not_complement_is_positive_property() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |tBaba|tIs|tNot|tNot|tWin|..|,
        };
        let baba = table.id_of("Baba").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert!(rules.object_has_property(&table, baba, Property::Win));
    }

    #[test]
    fn and_expands_subjects_and_complements() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |tBaba|tAnd|tFlag|tIs|tYou|tAnd|tWin|..|,
        };
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert!(rules.object_has_property(&table, baba, Property::You));
        assert!(rules.object_has_property(&table, baba, Property::Win));
        assert!(rules.object_has_property(&table, flag, Property::You));
        assert!(rules.object_has_property(&table, flag, Property::Win));
    }

    #[test]
    fn on_condition_requires_overlap() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |tBaba|tOn|tRock|tIs|tWin|..|,
            |Baba+Rock|..|,
            |Baba|..|,
        };
        let baba = table.id_of("Baba").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert!(rules.object_has_property_at(&board, &table, baba, 0, 1, Property::Win));
        assert!(!rules.object_has_property_at(&board, &table, baba, 0, 2, Property::Win));
    }

    #[test]
    fn facing_condition_uses_object_direction() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |tBaba|tFacing|tWall|tIs|tWin|..|,
            |>Baba|Wall|..|,
            |^Baba|Wall|..|,
        };
        let baba = table.id_of("Baba").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert!(rules.object_has_property_at(&board, &table, baba, 0, 1, Property::Win));
        assert!(!rules.object_has_property_at(&board, &table, baba, 0, 2, Property::Win));
    }

    #[test]
    fn on_not_and_not_on_conditions_are_distinct() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |tBaba|tOn|tNot|tWall|tAnd|tNot|tOn|tFlag|tIs|tWin|..|,
            |Baba+Rock|..|,
            |Baba+Wall|..|,
            |Baba+Flag|..|,
        };
        let baba = table.id_of("Baba").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert!(rules.object_has_property_at(&board, &table, baba, 0, 1, Property::Win));
        assert!(!rules.object_has_property_at(&board, &table, baba, 0, 2, Property::Win));
        assert!(!rules.object_has_property_at(&board, &table, baba, 0, 3, Property::Win));
    }

    #[test]
    fn complex_not_on_and_not_on_rule_is_derived() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |tNot|tBaba|tOn|tRock|tAnd|tNot|tOn|tWall|tIs|tNot|tNot|tWin|..|,
            |Flag+Rock|..|,
            |Baba+Rock|..|,
            |Flag+Wall|..|,
        };
        let flag = table.id_of("Flag").unwrap();
        let baba = table.id_of("Baba").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert!(rules.object_has_property_at(&board, &table, flag, 0, 1, Property::Win));
        assert!(!rules.object_has_property_at(&board, &table, baba, 0, 2, Property::Win));
        assert!(!rules.object_has_property_at(&board, &table, flag, 0, 3, Property::Win));
    }

    #[test]
    fn and_chain_can_switch_predicates() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |tBaba|tMake|tRock|tAnd|tFlag|tAnd|tHas|tWall|tAnd|tIce|tAnd|tIs|tYou|tAnd|tNot|tWin|..|,
        };
        derive_rules(&board, &mut table);
        let baba = table.id_of("Baba").unwrap();
        let rock = table.id_of("Rock").unwrap();
        let flag = table.id_of("Flag").unwrap();
        let wall = table.id_of("Wall").unwrap();
        let ice = table.id_of("Ice").unwrap();

        let rules = derive_rules(&board, &mut table);

        assert_eq!(
            rules.rule_count(simple_rule(
                Noun::Object(baba),
                Predicate::Make,
                Complement::Noun(Noun::Object(rock)),
            )),
            1
        );
        assert_eq!(
            rules.rule_count(simple_rule(
                Noun::Object(baba),
                Predicate::Make,
                Complement::Noun(Noun::Object(flag)),
            )),
            1
        );
        assert_eq!(
            rules.rule_count(simple_rule(
                Noun::Object(baba),
                Predicate::Has,
                Complement::Noun(Noun::Object(wall)),
            )),
            1
        );
        assert_eq!(
            rules.rule_count(simple_rule(
                Noun::Object(baba),
                Predicate::Has,
                Complement::Noun(Noun::Object(ice)),
            )),
            1
        );
        assert!(rules.object_has_property(&table, baba, Property::You));
        assert!(!rules.object_has_property(&table, baba, Property::Win));
    }

    #[test]
    fn level_is_stop_is_an_inherent_rule() {
        let mut table = default_object_table();
        let rules = derive_rules(&Board::new(3, 3), &mut table);

        if let Some(level_id) = table.id_of("Level") {
            assert!(rules.object_has_property(&table, level_id, Property::Stop));
            assert_eq!(
                rules.rule_count(simple_rule(
                    Noun::Object(level_id),
                    Predicate::Is,
                    Complement::Property(Property::Stop),
                )),
                1
            );
        }
    }
}
