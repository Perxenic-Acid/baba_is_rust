use crate::board::{Board, BoardObject};
use crate::object::{
    Complement, Noun, ObjectClass, ObjectId, ObjectTable, Predicate, Property, Rules, Word,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuleTarget {
    Object(ObjectId),
    Empty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TeleSource {
    object: BoardObject,
    x: usize,
    y: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TeleMove {
    object: BoardObject,
    from_x: usize,
    from_y: usize,
    to_x: usize,
    to_y: usize,
}

pub(crate) fn apply_transformations(board: &mut Board, table: &mut ObjectTable, rules: &Rules) {
    for y in 0..board.height {
        for x in 0..board.width {
            let Some(index) = board.index(x, y) else {
                continue;
            };

            let original = board.cells[index].objects.clone();
            let mut transformed = Vec::with_capacity(original.len());

            for object in original {
                let targets =
                    rule_targets_for_object(board, table, rules, object.id, x, y, Predicate::Is);

                if transformation_is_blocked(board, table, rules, object.id, x, y)
                    || targets.is_empty()
                {
                    transformed.push(object);
                    continue;
                }

                let mut unique_targets = Vec::new();
                for target in targets {
                    if !matches!(target, RuleTarget::Empty) && !unique_targets.contains(&target) {
                        unique_targets.push(target);
                    }
                }

                for (index, target) in unique_targets.into_iter().enumerate() {
                    let RuleTarget::Object(id) = target else {
                        continue;
                    };

                    let replacement = if index == 0 {
                        object.with_id(id)
                    } else {
                        BoardObject::spawned_like(id, object.direction, object.level_entry)
                    };
                    transformed.push(replacement);
                }
            }

            board.cells[index].objects = transformed;
        }
    }

    let empty_targets = rule_targets_for_empty(board, table, rules, Predicate::Is);
    if empty_targets.is_empty()
        || empty_targets
            .iter()
            .any(|target| matches!(target, RuleTarget::Empty))
    {
        return;
    }

    for y in 0..board.height {
        for x in 0..board.width {
            let Some(index) = board.index(x, y) else {
                continue;
            };

            if !board.cells[index].objects.is_empty() {
                continue;
            }

            for target in &empty_targets {
                let RuleTarget::Object(id) = *target else {
                    continue;
                };

                board.cells[index].objects.push(BoardObject::new(id));
            }
        }
    }
}

pub(crate) fn apply_sink(board: &mut Board, table: &mut ObjectTable, rules: &Rules) {
    for y in 0..board.height {
        for x in 0..board.width {
            let Some(index) = board.index(x, y) else {
                continue;
            };

            let original = board.cells[index].objects.clone();
            let mut counts = [0usize; 2];
            let mut has_sink = [false; 2];

            for object in &original {
                let layer = float_layer(board, table, rules, *object, x, y);
                counts[layer] += 1;
                has_sink[layer] |=
                    rules.object_has_property_at(board, table, object.id, x, y, Property::Sink);
            }

            if !(0..=1).any(|layer| counts[layer] >= 2 && has_sink[layer]) {
                continue;
            }

            let mut survivors = Vec::new();
            let mut destroyed = Vec::new();

            for object in original {
                let layer = float_layer(board, table, rules, object, x, y);
                if counts[layer] >= 2 && has_sink[layer] {
                    destroyed.push(object);
                } else {
                    survivors.push(object);
                }
            }

            board.cells[index].objects = survivors;
            spawn_has_for_all(board, table, rules, x, y, destroyed);
        }
    }
}

pub(crate) fn tele_branches(board: &Board, table: &ObjectTable, rules: &Rules) -> Vec<Board> {
    let choices = tele_move_choices(board, table, rules);

    if choices.is_empty() {
        return vec![board.clone()];
    }

    let mut selected = Vec::new();
    let mut boards = Vec::new();
    collect_tele_branches(board, &choices, 0, &mut selected, &mut boards);

    boards
}

fn tele_move_choices(board: &Board, table: &ObjectTable, rules: &Rules) -> Vec<Vec<TeleMove>> {
    let sources = tele_sources(board, table, rules);

    if sources.len() < 2 {
        return Vec::new();
    }

    let mut choices = Vec::new();

    for y in 0..board.height {
        for x in 0..board.width {
            let Some(cell) = board.get(x, y) else {
                continue;
            };

            for &object in &cell.objects {
                let moves = tele_moves_for_passenger(board, table, rules, &sources, object, x, y);
                if !moves.is_empty() {
                    choices.push(moves);
                }
            }
        }
    }

    choices
}

fn tele_sources(board: &Board, table: &ObjectTable, rules: &Rules) -> Vec<TeleSource> {
    let mut sources = Vec::new();

    for y in 0..board.height {
        for x in 0..board.width {
            let Some(cell) = board.get(x, y) else {
                continue;
            };

            for &object in &cell.objects {
                if rules.object_has_property_at(board, table, object.id, x, y, Property::Tele) {
                    sources.push(TeleSource { object, x, y });
                }
            }
        }
    }

    sources
}

fn tele_moves_for_passenger(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    sources: &[TeleSource],
    passenger: BoardObject,
    x: usize,
    y: usize,
) -> Vec<TeleMove> {
    let mut moves = Vec::new();

    for (source_index, source) in sources.iter().enumerate() {
        if !(source.x == x
            && source.y == y
            && source.object.id != passenger.id
            && object_float_matches(board, table, rules, source.object, passenger, x, y))
        {
            continue;
        }

        for destination in tele_destinations(sources, source_index, source.object.id) {
            let movement = TeleMove {
                object: passenger,
                from_x: x,
                from_y: y,
                to_x: destination.x,
                to_y: destination.y,
            };

            if !moves.contains(&movement) {
                moves.push(movement);
            }
        }
    }

    moves
}

fn tele_destinations(
    sources: &[TeleSource],
    source_index: usize,
    source_id: ObjectId,
) -> Vec<TeleSource> {
    sources
        .iter()
        .enumerate()
        .filter_map(|(index, source)| {
            (index != source_index && source.object.id == source_id).then_some(*source)
        })
        .collect()
}

fn collect_tele_branches(
    board: &Board,
    choices: &[Vec<TeleMove>],
    index: usize,
    selected: &mut Vec<TeleMove>,
    boards: &mut Vec<Board>,
) {
    if index == choices.len() {
        let mut next = board.clone();
        let mut moved = Vec::new();

        for movement in selected.iter() {
            if let Some(object) =
                next.take_object(movement.from_x, movement.from_y, movement.object)
            {
                moved.push((*movement, object));
            }
        }

        for (movement, object) in moved {
            next.add_object(movement.to_x, movement.to_y, object);
        }

        if !boards.contains(&next) {
            boards.push(next);
        }
        return;
    }

    for movement in &choices[index] {
        selected.push(*movement);
        collect_tele_branches(board, choices, index + 1, selected, boards);
        selected.pop();
    }
}

pub(crate) fn apply_defeat(board: &mut Board, table: &mut ObjectTable, rules: &Rules) {
    for y in 0..board.height {
        for x in 0..board.width {
            let Some(index) = board.index(x, y) else {
                continue;
            };

            let original = board.cells[index].objects.clone();
            let mut has_defeat = [false; 2];

            for object in &original {
                let layer = float_layer(board, table, rules, *object, x, y);
                has_defeat[layer] |=
                    rules.object_has_property_at(board, table, object.id, x, y, Property::Defeat);
            }

            if !has_defeat[0] && !has_defeat[1] {
                continue;
            }

            let mut survivors = Vec::new();
            let mut destroyed = Vec::new();

            for object in original {
                let layer = float_layer(board, table, rules, object, x, y);
                if has_defeat[layer]
                    && rules.object_has_property_at(board, table, object.id, x, y, Property::You)
                {
                    destroyed.push(object);
                } else {
                    survivors.push(object);
                }
            }

            board.cells[index].objects = survivors;
            spawn_has_for_all(board, table, rules, x, y, destroyed);
        }
    }
}

pub(crate) fn apply_open_shut(board: &mut Board, table: &mut ObjectTable, rules: &Rules) {
    for y in 0..board.height {
        for x in 0..board.width {
            let Some(index) = board.index(x, y) else {
                continue;
            };

            let original = board.cells[index].objects.clone();
            let mut has_open = [false; 2];
            let mut has_shut = [false; 2];

            for object in &original {
                let layer = float_layer(board, table, rules, *object, x, y);
                has_open[layer] |=
                    rules.object_has_property_at(board, table, object.id, x, y, Property::Open);
                has_shut[layer] |=
                    rules.object_has_property_at(board, table, object.id, x, y, Property::Shut);
            }

            if !(has_open[0] && has_shut[0]) && !(has_open[1] && has_shut[1]) {
                continue;
            }

            let mut survivors = Vec::new();
            let mut destroyed = Vec::new();

            for object in original {
                let layer = float_layer(board, table, rules, object, x, y);
                let destroys_on_layer = has_open[layer] && has_shut[layer];
                let is_open =
                    rules.object_has_property_at(board, table, object.id, x, y, Property::Open);
                let is_shut =
                    rules.object_has_property_at(board, table, object.id, x, y, Property::Shut);

                if destroys_on_layer && (is_open || is_shut) {
                    destroyed.push(object);
                } else {
                    survivors.push(object);
                }
            }

            board.cells[index].objects = survivors;
            spawn_has_for_all(board, table, rules, x, y, destroyed);
        }
    }
}

pub(crate) fn apply_make(board: &mut Board, table: &mut ObjectTable, rules: &Rules) {
    let start = board.clone();

    for y in 0..start.height {
        for x in 0..start.width {
            let Some(cell) = start.get(x, y) else {
                continue;
            };

            for object in &cell.objects {
                let targets =
                    rule_targets_for_object(board, table, rules, object.id, x, y, Predicate::Make);

                for target in targets {
                    let RuleTarget::Object(target) = target else {
                        continue;
                    };

                    if board.get(x, y).is_some_and(|cell| cell.contains(target)) {
                        continue;
                    }

                    board.add_object(x, y, BoardObject::with_direction(target, object.direction));
                }
            }
        }
    }
}

pub(crate) fn spawn_has_for_destroyed(
    board: &mut Board,
    table: &mut ObjectTable,
    rules: &Rules,
    x: usize,
    y: usize,
    destroyed: BoardObject,
) {
    let targets = rule_targets_for_object(board, table, rules, destroyed.id, x, y, Predicate::Has);

    for target in targets {
        let RuleTarget::Object(target) = target else {
            continue;
        };

        board.add_object(
            x,
            y,
            BoardObject::with_direction(target, destroyed.direction),
        );
    }
}

fn spawn_has_for_all(
    board: &mut Board,
    table: &mut ObjectTable,
    rules: &Rules,
    x: usize,
    y: usize,
    destroyed: Vec<BoardObject>,
) {
    for object in destroyed {
        spawn_has_for_destroyed(board, table, rules, x, y, object);
    }
}

fn float_layer(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    object: BoardObject,
    x: usize,
    y: usize,
) -> usize {
    usize::from(rules.object_has_property_at(board, table, object.id, x, y, Property::Float))
}

fn object_float_matches(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    a: BoardObject,
    b: BoardObject,
    x: usize,
    y: usize,
) -> bool {
    float_layer(board, table, rules, a, x, y) == float_layer(board, table, rules, b, x, y)
}

fn rule_targets_for_object(
    board: &Board,
    table: &mut ObjectTable,
    rules: &Rules,
    source_id: ObjectId,
    x: usize,
    y: usize,
    predicate: Predicate,
) -> Vec<RuleTarget> {
    let target_nouns = rules
        .iter_with_counts()
        .filter_map(|(rule, count)| {
            if rule.predicate != predicate
                || rule.complement_negated
                || !rule.applies_to_object_at(Some(board), table, source_id, x, y)
            {
                return None;
            }

            let Complement::Noun(target) = rule.complement else {
                return None;
            };

            Some((target, count))
        })
        .collect::<Vec<_>>();

    let all_ids = all_object_ids_for_board(board, table);
    let mut targets = Vec::new();

    for (target, count) in target_nouns {
        for _ in 0..count {
            targets.extend(rule_targets_for_noun(table, source_id, target, &all_ids));
        }
    }

    targets
}

fn rule_targets_for_empty(
    board: &Board,
    table: &mut ObjectTable,
    rules: &Rules,
    predicate: Predicate,
) -> Vec<RuleTarget> {
    let all_ids = all_object_ids_for_board(board, table);
    let mut targets = Vec::new();

    for (rule, count) in rules.iter_with_counts() {
        if rule.predicate != predicate || rule.complement_negated || !rule.applies_to_empty() {
            continue;
        }

        let Complement::Noun(target) = rule.complement else {
            continue;
        };

        for _ in 0..count {
            targets.extend(empty_rule_targets_for_noun(table, target, &all_ids));
        }
    }

    targets
}

fn transformation_is_blocked(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    source_id: ObjectId,
    x: usize,
    y: usize,
) -> bool {
    rules.iter().any(|rule| {
        if rule.predicate != Predicate::Is
            || rule.complement_negated
            || !rule.applies_to_object_at(Some(board), table, source_id, x, y)
        {
            return false;
        }

        match rule.complement {
            Complement::Noun(Noun::Object(target)) => target == source_id,
            Complement::Noun(Noun::Class(ObjectClass::Text)) => table.is_text_object(source_id),
            Complement::Noun(Noun::Class(ObjectClass::All)) => false,
            Complement::Noun(Noun::Class(ObjectClass::Empty)) => false,
            Complement::Property(_) => false,
        }
    })
}

fn rule_targets_for_noun(
    table: &mut ObjectTable,
    source_id: ObjectId,
    noun: Noun,
    all_ids: &[ObjectId],
) -> Vec<RuleTarget> {
    match noun {
        Noun::Object(id) => vec![RuleTarget::Object(id)],
        Noun::Class(ObjectClass::Text) => table
            .insert_text_object_for(source_id)
            .map(RuleTarget::Object)
            .into_iter()
            .collect(),
        Noun::Class(ObjectClass::All) => all_ids.iter().copied().map(RuleTarget::Object).collect(),
        Noun::Class(ObjectClass::Empty) => vec![RuleTarget::Empty],
    }
}

fn empty_rule_targets_for_noun(
    table: &mut ObjectTable,
    noun: Noun,
    all_ids: &[ObjectId],
) -> Vec<RuleTarget> {
    match noun {
        Noun::Object(id) => vec![RuleTarget::Object(id)],
        Noun::Class(ObjectClass::Text) => vec![RuleTarget::Object(table.insert_text_word("Empty"))],
        Noun::Class(ObjectClass::All) => all_ids.iter().copied().map(RuleTarget::Object).collect(),
        Noun::Class(ObjectClass::Empty) => vec![RuleTarget::Empty],
    }
}

fn all_object_ids_for_board(board: &Board, table: &mut ObjectTable) -> Vec<ObjectId> {
    let mut ids = Vec::new();

    for cell in &board.cells {
        for object in &cell.objects {
            if is_all_object(table, object.id) && !ids.contains(&object.id) {
                ids.push(object.id);
            }

            if let Some(Word::Noun(Noun::Object(id))) =
                table.inherent_text_word_or_insert(object.id)
                && is_all_object(table, id)
                && !ids.contains(&id)
            {
                ids.push(id);
            }
        }
    }

    ids.sort_unstable();
    ids
}

fn is_all_object(table: &ObjectTable, id: ObjectId) -> bool {
    !table.is_text_object(id) && table.id_of("Level") != Some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Board, BoardObject, Direction};
    use crate::object::{
        default_object_table, Complement, Noun, ObjectClass, ObjectTable, Predicate, Property,
        Rules,
    };

    fn setup_table_and_rules() -> (ObjectTable, ObjectId, ObjectId, ObjectId) {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();
        let wall = table.id_of("Wall").unwrap();
        (table, baba, flag, wall)
    }

    // --- apply_transformations ---

    #[test]
    fn transformation_converts_object_to_another() {
        let (mut table, baba, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add(
            Noun::Object(baba),
            Predicate::Is,
            Complement::Noun(Noun::Object(flag)),
        );

        let mut board = Board::new(3, 1);
        board.add(1, 0, baba);

        apply_transformations(&mut board, &mut table, &rules);

        let cell = board.get(1, 0).unwrap();
        assert!(cell.contains(flag));
        assert!(!cell.contains(baba));
    }

    #[test]
    fn transformation_blocked_when_target_is_self() {
        let (mut table, baba, _, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add(
            Noun::Object(baba),
            Predicate::Is,
            Complement::Noun(Noun::Object(baba)),
        );

        let mut board = Board::new(3, 1);
        board.add(1, 0, baba);

        apply_transformations(&mut board, &mut table, &rules);

        let cell = board.get(1, 0).unwrap();
        assert!(cell.contains(baba));
        assert_eq!(cell.objects.len(), 1);
    }

    #[test]
    fn transformation_empty_is_noun_fills_empty_cells() {
        let (mut table, _baba, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add(
            Noun::Class(ObjectClass::Empty),
            Predicate::Is,
            Complement::Noun(Noun::Object(flag)),
        );

        let mut board = Board::new(2, 1);

        apply_transformations(&mut board, &mut table, &rules);

        assert!(board.get(0, 0).unwrap().contains(flag));
        assert!(board.get(1, 0).unwrap().contains(flag));
    }

    #[test]
    fn transformation_preserves_direction() {
        let (mut table, baba, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add(
            Noun::Object(baba),
            Predicate::Is,
            Complement::Noun(Noun::Object(flag)),
        );

        let mut board = Board::new(2, 1);
        board.add_with_direction(0, 0, baba, Direction::Up);

        apply_transformations(&mut board, &mut table, &rules);

        let cell = board.get(0, 0).unwrap();
        assert!(cell.contains(flag));
        assert_eq!(cell.objects[0].direction, Direction::Up);
    }

    // --- apply_sink ---

    #[test]
    fn sink_clears_sink_and_overlapping_objects() {
        let (mut table, baba, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add_object_property(flag, Property::Sink);

        let mut board = Board::new(2, 1);
        board.add(0, 0, baba);
        board.add(0, 0, flag);

        apply_sink(&mut board, &mut table, &rules);

        assert!(board.get(0, 0).unwrap().objects.is_empty());
    }

    #[test]
    fn sink_does_nothing_with_single_object() {
        let (mut table, _, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add_object_property(flag, Property::Sink);

        let mut board = Board::new(2, 1);
        board.add(0, 0, flag);

        apply_sink(&mut board, &mut table, &rules);

        assert!(board.get(0, 0).unwrap().contains(flag));
    }

    #[test]
    fn sink_does_not_affect_other_cells() {
        let (mut table, baba, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add_object_property(flag, Property::Sink);

        let mut board = Board::new(2, 1);
        board.add(0, 0, baba);
        board.add(0, 0, flag);
        board.add(1, 0, baba);

        apply_sink(&mut board, &mut table, &rules);

        assert!(board.get(1, 0).unwrap().contains(baba));
    }

    // --- apply_defeat ---

    #[test]
    fn defeat_removes_you_objects_when_defeat_present() {
        let (mut table, baba, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add_object_property(flag, Property::Defeat);
        rules.add_object_property(baba, Property::You);

        let mut board = Board::new(2, 1);
        board.add(0, 0, baba);
        board.add(0, 0, flag);

        apply_defeat(&mut board, &mut table, &rules);

        let cell = board.get(0, 0).unwrap();
        assert!(cell.contains(flag));
        assert!(!cell.contains(baba));
    }

    #[test]
    fn defeat_does_nothing_without_you() {
        let (mut table, baba, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add_object_property(flag, Property::Defeat);

        let mut board = Board::new(2, 1);
        board.add(0, 0, baba);
        board.add(0, 0, flag);

        apply_defeat(&mut board, &mut table, &rules);

        let cell = board.get(0, 0).unwrap();
        assert!(cell.contains(baba));
        assert!(cell.contains(flag));
    }

    #[test]
    fn defeat_does_not_affect_separate_cells() {
        let (mut table, baba, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add_object_property(flag, Property::Defeat);
        rules.add_object_property(baba, Property::You);

        let mut board = Board::new(2, 1);
        board.add(0, 0, flag);
        board.add(1, 0, baba);

        apply_defeat(&mut board, &mut table, &rules);

        assert!(board.get(1, 0).unwrap().contains(baba));
    }

    // --- apply_open_shut ---

    #[test]
    fn open_shut_removes_both_open_and_shut_objects() {
        let (mut table, baba, flag, wall) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add_object_property(flag, Property::Open);
        rules.add_object_property(wall, Property::Shut);

        let mut board = Board::new(2, 1);
        board.add(0, 0, flag);
        board.add(0, 0, wall);
        board.add(0, 0, baba);

        apply_open_shut(&mut board, &mut table, &rules);

        let cell = board.get(0, 0).unwrap();
        assert!(!cell.contains(flag));
        assert!(!cell.contains(wall));
        assert!(cell.contains(baba));
    }

    #[test]
    fn open_without_shut_does_nothing() {
        let (mut table, _, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add_object_property(flag, Property::Open);

        let mut board = Board::new(2, 1);
        board.add(0, 0, flag);

        apply_open_shut(&mut board, &mut table, &rules);

        assert!(board.get(0, 0).unwrap().contains(flag));
    }

    // --- apply_make ---

    #[test]
    fn make_spawns_target_object() {
        let (mut table, baba, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add(
            Noun::Object(baba),
            Predicate::Make,
            Complement::Noun(Noun::Object(flag)),
        );

        let mut board = Board::new(2, 1);
        board.add(0, 0, baba);

        apply_make(&mut board, &mut table, &rules);

        let cell = board.get(0, 0).unwrap();
        assert!(cell.contains(baba));
        assert!(cell.contains(flag));
    }

    #[test]
    fn make_does_not_duplicate_existing() {
        let (mut table, baba, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add(
            Noun::Object(baba),
            Predicate::Make,
            Complement::Noun(Noun::Object(flag)),
        );

        let mut board = Board::new(2, 1);
        board.add(0, 0, baba);
        board.add(0, 0, flag);

        apply_make(&mut board, &mut table, &rules);

        let cell = board.get(0, 0).unwrap();
        let flag_count = cell.objects.iter().filter(|o| o.id == flag).count();
        assert_eq!(flag_count, 1);
    }

    // --- spawn_has_for_destroyed ---

    #[test]
    fn has_spawns_target_when_object_destroyed() {
        let (mut table, baba, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add(
            Noun::Object(baba),
            Predicate::Has,
            Complement::Noun(Noun::Object(flag)),
        );

        let mut board = Board::new(2, 1);
        let destroyed = BoardObject::new(baba);

        spawn_has_for_destroyed(&mut board, &mut table, &rules, 0, 0, destroyed);

        assert!(board.get(0, 0).unwrap().contains(flag));
    }

    #[test]
    fn has_does_nothing_without_rule() {
        let (mut table, baba, _, _) = setup_table_and_rules();
        let rules = Rules::new();

        let mut board = Board::new(2, 1);
        let destroyed = BoardObject::new(baba);

        spawn_has_for_destroyed(&mut board, &mut table, &rules, 0, 0, destroyed);

        assert!(board.get(0, 0).unwrap().objects.is_empty());
    }

    // --- tele_branches ---

    #[test]
    fn tele_branches_returns_original_without_tele() {
        let (table, _, _, _) = setup_table_and_rules();
        let rules = Rules::new();
        let board = Board::new(2, 1);

        let branches = tele_branches(&board, &table, &rules);

        assert_eq!(branches.len(), 1);
        assert_eq!(branches[0], board);
    }

    #[test]
    fn tele_needs_at_least_two_sources() {
        let (table, _, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add_object_property(flag, Property::Tele);

        let mut board = Board::new(3, 1);
        board.add(0, 0, flag);

        let branches = tele_branches(&board, &table, &rules);

        assert_eq!(branches.len(), 1);
    }

    // --- float_layer ---

    #[test]
    fn float_layer_returns_one_for_floating() {
        let (table, _, flag, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add_object_property(flag, Property::Float);

        let board = Board::new(2, 1);
        let obj = BoardObject::new(flag);
        assert_eq!(float_layer(&board, &table, &rules, obj, 0, 0), 1);
    }

    #[test]
    fn float_layer_returns_zero_for_non_floating() {
        let (table, baba, _, _) = setup_table_and_rules();
        let rules = Rules::new();

        let board = Board::new(2, 1);
        let obj = BoardObject::new(baba);
        assert_eq!(float_layer(&board, &table, &rules, obj, 0, 0), 0);
    }

    // --- transformation_is_blocked ---

    #[test]
    fn transformation_blocked_by_self_identity_rule() {
        let (table, baba, _, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add(
            Noun::Object(baba),
            Predicate::Is,
            Complement::Noun(Noun::Object(baba)),
        );

        let mut board = Board::new(2, 1);
        board.add(0, 0, baba);

        assert!(transformation_is_blocked(
            &board, &table, &rules, baba, 0, 0
        ));
    }

    #[test]
    fn transformation_not_blocked_by_property_rule() {
        let (table, baba, _, _) = setup_table_and_rules();
        let mut rules = Rules::new();
        rules.add_object_property(baba, Property::You);

        let mut board = Board::new(2, 1);
        board.add(0, 0, baba);

        assert!(!transformation_is_blocked(
            &board, &table, &rules, baba, 0, 0
        ));
    }

    // --- all_object_ids_for_board ---

    #[test]
    fn all_object_ids_excludes_text_and_level() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();
        let text_baba = table.id_of("text_Baba").unwrap();
        let level = table.id_of("Level").unwrap();

        let mut board = Board::new(4, 1);
        board.add(0, 0, baba);
        board.add(1, 0, flag);
        board.add(2, 0, text_baba);
        board.add(3, 0, level);

        let ids = all_object_ids_for_board(&board, &mut table);
        assert!(ids.contains(&baba));
        assert!(ids.contains(&flag));
        assert!(!ids.contains(&text_baba));
        assert!(!ids.contains(&level));
    }

    #[test]
    fn all_object_ids_deduplicates() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();

        let mut board = Board::new(2, 1);
        board.add(0, 0, baba);
        board.add(1, 0, baba);

        let ids = all_object_ids_for_board(&board, &mut table);
        assert_eq!(ids.iter().filter(|&&id| id == baba).count(), 1);
    }
}
