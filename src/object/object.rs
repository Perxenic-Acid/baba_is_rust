use std::collections::{BTreeMap, HashMap};

use crate::board::Board;

pub const TEXT_PREFIX: &str = "text_";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjectId(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Property {
    You,
    Win,
    Push,
    Stop,
    Shift,
    Move,
    Sink,
    Defeat,
    Open,
    Shut,
    Swap,
    Tele,
    Float,
    Word,
    Select,
    Path,
    Level,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ObjectClass {
    Text,
    All,
    Empty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Predicate {
    Is,
    Has,
    Make,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Modifier {
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ConditionPredicate {
    On,
    Facing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Connector {
    And,
}

/// 规则中的主语。
///
/// 例如：
///
/// - Flag Is Win       => Noun::Object(flag)
/// - Text Is Push      => Noun::Class(ObjectClass::Text)
/// - All Is Stop       => Noun::Class(ObjectClass::All)
/// - Empty Is You      => Noun::Class(ObjectClass::Empty)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Noun {
    Object(ObjectId),
    Class(ObjectClass),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NounPhrase {
    pub noun: Noun,
    pub negated: bool,
}

impl NounPhrase {
    pub fn new(noun: Noun) -> Self {
        Self {
            noun,
            negated: false,
        }
    }

    pub fn negated(noun: Noun) -> Self {
        Self {
            noun,
            negated: true,
        }
    }
}

/// 一个对象在规则解析阶段被解释出来的“词义”。
///
/// 例如：
///
/// - text_Flag -> Word::Noun(Noun::Object(flag))
/// - text_Text -> Word::Noun(Noun::Class(ObjectClass::Text))
/// - text_Is   -> Word::Predicate(Is)
/// - text_Has  -> Word::Predicate(Has)
/// - text_Win  -> Word::Property(Property::Win)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Word {
    Noun(Noun),
    Predicate(Predicate),
    Property(Property),
    Modifier(Modifier),
    ConditionPredicate(ConditionPredicate),
    Connector(Connector),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Complement {
    Noun(Noun),
    Property(Property),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RuleCondition {
    On {
        condition_negated: bool,
        target: NounPhrase,
    },
    Facing {
        condition_negated: bool,
        target: NounPhrase,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Rule {
    pub noun: Noun,
    pub subject_negated: bool,
    pub conditions: Vec<RuleCondition>,
    pub predicate: Predicate,
    pub complement: Complement,
    pub complement_negated: bool,
}

impl Rule {
    pub fn new(noun: Noun, predicate: Predicate, complement: Complement) -> Self {
        Self {
            noun,
            subject_negated: false,
            conditions: Vec::new(),
            predicate,
            complement,
            complement_negated: false,
        }
    }

    pub fn applies_to_object_at(
        &self,
        board: Option<&Board>,
        table: &ObjectTable,
        id: ObjectId,
        x: usize,
        y: usize,
    ) -> bool {
        if !noun_phrase_matches_source_object(
            table,
            id,
            &NounPhrase {
                noun: self.noun,
                negated: self.subject_negated,
            },
        ) {
            return false;
        }

        self.conditions
            .iter()
            .all(|condition| condition_matches(board, table, id, x, y, condition))
    }

    pub fn applies_to_empty(&self) -> bool {
        noun_phrase_matches_empty_source(&NounPhrase {
            noun: self.noun,
            negated: self.subject_negated,
        }) && self.conditions.is_empty()
    }

    pub fn subject_matches_object(&self, table: &ObjectTable, id: ObjectId) -> bool {
        noun_phrase_matches_source_object(
            table,
            id,
            &NounPhrase {
                noun: self.noun,
                negated: self.subject_negated,
            },
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub name: String,
}

impl Object {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ObjectTable {
    objects: Vec<Object>,
    by_name: HashMap<String, ObjectId>,
}

impl ObjectTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, name: &str) -> ObjectId {
        if let Some(&id) = self.by_name.get(name) {
            return id;
        }

        let id = ObjectId(self.objects.len());

        self.objects.push(Object::new(name));
        self.by_name.insert(name.to_string(), id);

        id
    }

    /// 插入普通对象，并顺便插入对应的 text_ 对象。
    ///
    /// 例如：
    ///
    /// ```text
    /// Flag
    /// text_Flag
    /// ```
    pub fn insert_object_family(&mut self, name: &str) -> ObjectId {
        let id = self.insert(name);
        self.insert_text_word(name);
        id
    }

    /// 插入一个 text_ 开头的文本对象。
    ///
    /// 例如：
    ///
    /// ```text
    /// insert_text_word("Flag") -> text_Flag
    /// insert_text_word("Is")   -> text_Is
    /// insert_text_word("Word") -> text_Word
    /// ```
    pub fn insert_text_word(&mut self, atom: &str) -> ObjectId {
        let name = format!("{TEXT_PREFIX}{atom}");
        self.insert(&name)
    }

    pub fn insert_text_object_for(&mut self, id: ObjectId) -> Option<ObjectId> {
        let name = self.name(id)?.to_string();
        Some(self.insert_text_word(&name))
    }

    pub fn get(&self, id: ObjectId) -> Option<&Object> {
        self.objects.get(id.0)
    }

    pub fn name(&self, id: ObjectId) -> Option<&str> {
        self.objects.get(id.0).map(|object| object.name.as_str())
    }

    pub fn id_of(&self, name: &str) -> Option<ObjectId> {
        self.by_name.get(name).copied()
    }

    pub fn contains_name(&self, name: &str) -> bool {
        self.by_name.contains_key(name)
    }

    pub fn len(&self) -> usize {
        self.objects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (ObjectId, &Object)> {
        self.objects
            .iter()
            .enumerate()
            .map(|(i, object)| (ObjectId(i), object))
    }

    /// 判断某个对象是不是 text_ 对象。
    pub fn is_text_object(&self, id: ObjectId) -> bool {
        self.name(id)
            .is_some_and(|name| name.starts_with(TEXT_PREFIX))
    }

    /// 如果对象名以 text_ 开头，则去掉最前面的一个 text_。
    ///
    /// 只去掉一个。
    ///
    /// 所以：
    ///
    /// ```text
    /// text_Flag      -> Flag
    /// text_text_Flag -> text_Flag
    /// ```
    pub fn stripped_text_atom(&self, id: ObjectId) -> Option<&str> {
        let name = self.name(id)?;
        name.strip_prefix(TEXT_PREFIX)
    }

    /// 把一个“词原子”解释成规则词义。
    ///
    /// 例如：
    ///
    /// ```text
    /// Flag -> Noun(Object(flag))
    /// Text -> Noun(Class(Text))
    /// Is   -> Predicate(Is)
    /// Has  -> Predicate(Has)
    /// Make -> Predicate(Make)
    /// You  -> Property(You)
    /// Win  -> Property(Win)
    /// Word -> Property(Word)
    /// ```
    pub fn parse_word_atom(&self, atom: &str) -> Option<Word> {
        match atom {
            "Text" => Some(Word::Noun(Noun::Class(ObjectClass::Text))),
            "All" => Some(Word::Noun(Noun::Class(ObjectClass::All))),
            "Empty" => Some(Word::Noun(Noun::Class(ObjectClass::Empty))),

            "Is" => Some(Word::Predicate(Predicate::Is)),
            "Has" => Some(Word::Predicate(Predicate::Has)),
            "Make" => Some(Word::Predicate(Predicate::Make)),

            "Not" => Some(Word::Modifier(Modifier::Not)),
            "On" => Some(Word::ConditionPredicate(ConditionPredicate::On)),
            "Facing" => Some(Word::ConditionPredicate(ConditionPredicate::Facing)),
            "And" => Some(Word::Connector(Connector::And)),

            "You" => Some(Word::Property(Property::You)),
            "Win" => Some(Word::Property(Property::Win)),
            "Push" => Some(Word::Property(Property::Push)),
            "Stop" => Some(Word::Property(Property::Stop)),
            "Shift" => Some(Word::Property(Property::Shift)),
            "Move" => Some(Word::Property(Property::Move)),
            "Sink" => Some(Word::Property(Property::Sink)),
            "Defeat" => Some(Word::Property(Property::Defeat)),
            "Open" => Some(Word::Property(Property::Open)),
            "Shut" => Some(Word::Property(Property::Shut)),
            "Swap" => Some(Word::Property(Property::Swap)),
            "Tele" => Some(Word::Property(Property::Tele)),
            "Float" => Some(Word::Property(Property::Float)),
            "Word" => Some(Word::Property(Property::Word)),
            "Select" => Some(Word::Property(Property::Select)),
            "Path" => Some(Word::Property(Property::Path)),
            "Level" => self.id_of("Level").map(|id| Word::Noun(Noun::Object(id))),

            name => self.id_of(name).map(|id| Word::Noun(Noun::Object(id))),
        }
    }

    pub fn parse_or_insert_word_atom(&mut self, atom: &str) -> Option<Word> {
        match atom {
            "Text" => Some(Word::Noun(Noun::Class(ObjectClass::Text))),
            "All" => Some(Word::Noun(Noun::Class(ObjectClass::All))),
            "Empty" => Some(Word::Noun(Noun::Class(ObjectClass::Empty))),

            "Is" => Some(Word::Predicate(Predicate::Is)),
            "Has" => Some(Word::Predicate(Predicate::Has)),
            "Make" => Some(Word::Predicate(Predicate::Make)),

            "Not" => Some(Word::Modifier(Modifier::Not)),
            "On" => Some(Word::ConditionPredicate(ConditionPredicate::On)),
            "Facing" => Some(Word::ConditionPredicate(ConditionPredicate::Facing)),
            "And" => Some(Word::Connector(Connector::And)),

            "You" => Some(Word::Property(Property::You)),
            "Win" => Some(Word::Property(Property::Win)),
            "Push" => Some(Word::Property(Property::Push)),
            "Stop" => Some(Word::Property(Property::Stop)),
            "Shift" => Some(Word::Property(Property::Shift)),
            "Move" => Some(Word::Property(Property::Move)),
            "Sink" => Some(Word::Property(Property::Sink)),
            "Defeat" => Some(Word::Property(Property::Defeat)),
            "Open" => Some(Word::Property(Property::Open)),
            "Shut" => Some(Word::Property(Property::Shut)),
            "Swap" => Some(Word::Property(Property::Swap)),
            "Tele" => Some(Word::Property(Property::Tele)),
            "Float" => Some(Word::Property(Property::Float)),
            "Word" => Some(Word::Property(Property::Word)),
            "Select" => Some(Word::Property(Property::Select)),
            "Path" => Some(Word::Property(Property::Path)),
            "Level" => {
                let id = self.insert_object_family("Level");
                Some(Word::Noun(Noun::Object(id)))
            }

            name => {
                let id = self.insert_object_family(name);
                Some(Word::Noun(Noun::Object(id)))
            }
        }
    }

    pub fn inherent_text_word_or_insert(&mut self, id: ObjectId) -> Option<Word> {
        let atom = self.stripped_text_atom(id)?.to_string();
        self.parse_or_insert_word_atom(&atom)
    }

    pub fn word_property_word_or_insert(&mut self, id: ObjectId) -> Option<Word> {
        let name = self.name(id)?.to_string();
        self.parse_or_insert_word_atom(&name)
    }

    /// text_ 对象的固有词义。
    ///
    /// 例如：
    ///
    /// ```text
    /// text_Flag -> Flag
    /// text_Is   -> Is
    /// text_Win  -> Win
    /// ```
    pub fn inherent_text_word(&self, id: ObjectId) -> Option<Word> {
        let atom = self.stripped_text_atom(id)?;
        self.parse_word_atom(atom)
    }

    /// Word 属性产生的词义。
    ///
    /// 如果 Flag 有 Word，则 Flag 本身可以作为 text_Flag 参与解析。
    ///
    /// 所以这里不是去掉 text_，而是直接拿对象本身的名字解释。
    ///
    /// 例如：
    ///
    /// ```text
    /// Flag      with Word -> Flag
    /// Baba      with Word -> Baba
    /// text_Flag with Word -> text_Flag
    /// ```
    pub fn word_property_word(&self, id: ObjectId) -> Option<Word> {
        let name = self.name(id)?;
        self.parse_word_atom(name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rules {
    rules: BTreeMap<Rule, usize>,
}

impl Rules {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, noun: Noun, predicate: Predicate, complement: Complement) -> bool {
        self.add_rule(Rule::new(noun, predicate, complement))
    }

    pub fn add_rule(&mut self, rule: Rule) -> bool {
        let count = self.rules.entry(rule).or_default();

        *count += 1;
        true
    }

    pub fn iter(&self) -> impl Iterator<Item = Rule> + '_ {
        self.rules.keys().cloned()
    }

    pub fn iter_with_counts(&self) -> impl Iterator<Item = (Rule, usize)> + '_ {
        self.rules
            .iter()
            .map(|(rule, &count)| (rule.clone(), count))
    }

    pub fn rule_count(&self, rule: Rule) -> usize {
        self.rules.get(&rule).copied().unwrap_or(0)
    }

    pub fn add_object_property(&mut self, id: ObjectId, property: Property) -> bool {
        self.add(
            Noun::Object(id),
            Predicate::Is,
            Complement::Property(property),
        )
    }

    pub fn add_class_property(&mut self, class: ObjectClass, property: Property) -> bool {
        self.add(
            Noun::Class(class),
            Predicate::Is,
            Complement::Property(property),
        )
    }

    pub fn object_has_explicit_property(&self, id: ObjectId, property: Property) -> bool {
        self.object_has_explicit_property_in_context(None, &ObjectTable::new(), id, 0, 0, property)
    }

    pub fn class_has_property(&self, class: ObjectClass, property: Property) -> bool {
        self.rules.keys().any(|rule| {
            rule.noun == Noun::Class(class)
                && !rule.subject_negated
                && rule.conditions.is_empty()
                && rule.predicate == Predicate::Is
                && rule.complement == Complement::Property(property)
                && !rule.complement_negated
        })
    }

    pub fn empty_has_property(&self, property: Property) -> bool {
        let positive = self.rules.keys().any(|rule| {
            rule.predicate == Predicate::Is
                && rule.complement == Complement::Property(property)
                && !rule.complement_negated
                && rule.applies_to_empty()
        });

        positive && !self.empty_has_negative_property(property)
    }

    fn empty_has_negative_property(&self, property: Property) -> bool {
        self.rules.keys().any(|rule| {
            rule.predicate == Predicate::Is
                && rule.complement == Complement::Property(property)
                && rule.complement_negated
                && rule.applies_to_empty()
        })
    }

    /// 判断对象当前是否具有某性质。
    ///
    /// 这里会处理：
    ///
    /// ```text
    /// Flag Is Win
    /// Text Is Push
    /// Text Is Word
    /// ```
    pub fn object_has_property(
        &self,
        table: &ObjectTable,
        id: ObjectId,
        property: Property,
    ) -> bool {
        self.object_has_property_in_context(None, table, id, 0, 0, property)
    }

    pub fn object_has_property_at(
        &self,
        board: &Board,
        table: &ObjectTable,
        id: ObjectId,
        x: usize,
        y: usize,
        property: Property,
    ) -> bool {
        self.object_has_property_in_context(Some(board), table, id, x, y, property)
    }

    pub fn object_has_property_mut(
        &self,
        table: &mut ObjectTable,
        id: ObjectId,
        property: Property,
    ) -> bool {
        self.object_has_property(table, id, property)
    }

    fn object_has_property_in_context(
        &self,
        board: Option<&Board>,
        table: &ObjectTable,
        id: ObjectId,
        x: usize,
        y: usize,
        property: Property,
    ) -> bool {
        let positive = self
            .object_has_explicit_property_in_context(board, table, id, x, y, property)
            || (table.is_text_object(id)
                && property != Property::Word
                && self.class_has_property(ObjectClass::Text, property));

        if !positive {
            return false;
        }

        !self.object_has_negative_property_in_context(board, table, id, x, y, property)
    }

    fn object_has_explicit_property_in_context(
        &self,
        board: Option<&Board>,
        table: &ObjectTable,
        id: ObjectId,
        x: usize,
        y: usize,
        property: Property,
    ) -> bool {
        self.rules.keys().any(|rule| {
            rule.predicate == Predicate::Is
                && rule.complement == Complement::Property(property)
                && !(property == Property::Word
                    && rule.noun == Noun::Class(ObjectClass::Text)
                    && !rule.subject_negated)
                && !rule.complement_negated
                && rule.applies_to_object_at(board, table, id, x, y)
        })
    }

    fn object_has_negative_property_in_context(
        &self,
        board: Option<&Board>,
        table: &ObjectTable,
        id: ObjectId,
        x: usize,
        y: usize,
        property: Property,
    ) -> bool {
        self.rules.keys().any(|rule| {
            rule.predicate == Predicate::Is
                && rule.complement == Complement::Property(property)
                && !(property == Property::Word
                    && rule.noun == Noun::Class(ObjectClass::Text)
                    && !rule.subject_negated)
                && rule.complement_negated
                && rule.applies_to_object_at(board, table, id, x, y)
        })
    }

    pub fn merge_from(&mut self, other: &Rules) -> bool {
        let mut changed = false;

        for (rule, count) in other.iter_with_counts() {
            let entry = self.rules.entry(rule).or_default();
            let previous = *entry;

            *entry += count;
            changed |= *entry != previous;
        }

        changed
    }
}

fn condition_matches(
    board: Option<&Board>,
    table: &ObjectTable,
    source_id: ObjectId,
    x: usize,
    y: usize,
    condition: &RuleCondition,
) -> bool {
    let Some(board) = board else {
        return false;
    };

    match condition {
        RuleCondition::On {
            condition_negated,
            target,
        } => {
            let matches = board.get(x, y).is_some_and(|cell| {
                cell.objects.iter().any(|object| {
                    object.id != source_id
                        && noun_phrase_matches_condition_target(table, object.id, target)
                })
            });

            if *condition_negated {
                !matches
            } else {
                matches
            }
        }
        RuleCondition::Facing {
            condition_negated,
            target,
        } => {
            let matches = facing_condition_matches(board, table, source_id, x, y, target);

            if *condition_negated {
                !matches
            } else {
                matches
            }
        }
    }
}

fn facing_condition_matches(
    board: &Board,
    table: &ObjectTable,
    source_id: ObjectId,
    x: usize,
    y: usize,
    target: &NounPhrase,
) -> bool {
    board.get(x, y).is_some_and(|cell| {
        cell.objects
            .iter()
            .filter(|object| object.id == source_id)
            .any(|object| {
                let (dx, dy) = object.direction.delta();
                let Some(target_x) = x.checked_add_signed(dx) else {
                    return false;
                };
                let Some(target_y) = y.checked_add_signed(dy) else {
                    return false;
                };
                let Some(target_cell) = board.get(target_x, target_y) else {
                    return false;
                };

                condition_target_matches_cell(table, target_cell, target)
            })
    })
}

fn condition_target_matches_cell(
    table: &ObjectTable,
    cell: &crate::board::Cell,
    target: &NounPhrase,
) -> bool {
    match (target.noun, target.negated) {
        (Noun::Class(ObjectClass::Empty), false) => cell.objects.is_empty(),
        (Noun::Class(ObjectClass::Empty), true) => !cell.objects.is_empty(),
        _ => cell
            .objects
            .iter()
            .any(|object| noun_phrase_matches_condition_target(table, object.id, target)),
    }
}

fn noun_phrase_matches_source_object(
    table: &ObjectTable,
    id: ObjectId,
    phrase: &NounPhrase,
) -> bool {
    match (phrase.noun, phrase.negated) {
        (Noun::Object(target), false) => id == target,
        (Noun::Object(target), true) => is_all_object(table, id) && id != target,
        (Noun::Class(ObjectClass::Text), false) => table.is_text_object(id),
        (Noun::Class(ObjectClass::Text), true) => is_all_object(table, id),
        (Noun::Class(ObjectClass::All), false) => is_all_object(table, id),
        (Noun::Class(ObjectClass::All), true) => {
            table.is_text_object(id) && !is_level_object(table, id)
        }
        (Noun::Class(ObjectClass::Empty), false) => false,
        (Noun::Class(ObjectClass::Empty), true) => is_all_object(table, id),
    }
}

fn noun_phrase_matches_condition_target(
    table: &ObjectTable,
    id: ObjectId,
    phrase: &NounPhrase,
) -> bool {
    match (phrase.noun, phrase.negated) {
        (Noun::Object(target), false) => id == target,
        (Noun::Object(target), true) => id != target && !is_level_object(table, id),
        (Noun::Class(ObjectClass::Text), false) => table.is_text_object(id),
        (Noun::Class(ObjectClass::Text), true) => is_all_object(table, id),
        (Noun::Class(ObjectClass::All), false) => is_all_object(table, id),
        (Noun::Class(ObjectClass::All), true) => {
            table.is_text_object(id) && !is_level_object(table, id)
        }
        (Noun::Class(ObjectClass::Empty), false) => false,
        (Noun::Class(ObjectClass::Empty), true) => !is_level_object(table, id),
    }
}

fn noun_phrase_matches_empty_source(phrase: &NounPhrase) -> bool {
    matches!(
        (phrase.noun, phrase.negated),
        (Noun::Class(ObjectClass::Empty), false) | (Noun::Class(ObjectClass::All), true)
    )
}

fn is_all_object(table: &ObjectTable, id: ObjectId) -> bool {
    !table.is_text_object(id) && !is_level_object(table, id)
}

fn is_level_object(table: &ObjectTable, id: ObjectId) -> bool {
    table.id_of("Level") == Some(id)
}

/// 默认对象表。
///
/// 包含：
///
/// ```text
/// Baba
/// Flag
/// Wall
/// Box
///
/// text_Baba
/// text_Flag
/// text_Wall
/// text_Box
///
/// text_Text
/// text_All
/// text_Empty
/// text_Is
/// text_Has
/// text_Make
/// text_Not
/// text_On
/// text_Facing
/// text_And
/// text_You
/// text_Win
/// text_Push
/// text_Stop
/// text_Shift
/// text_Move
/// text_Sink
/// text_Defeat
/// text_Open
/// text_Shut
/// text_Swap
/// text_Tele
/// text_Float
/// text_Word
/// text_Select
/// text_Path
/// text_Level
/// ```
pub fn default_object_table() -> ObjectTable {
    let mut table = ObjectTable::new();

    table.insert_object_family("Baba");
    table.insert_object_family("Flag");
    table.insert_object_family("Wall");
    table.insert_object_family("Box");
    table.insert_object_family("Cursor");
    table.insert_object_family("Level");
    table.insert_object_family("Line");

    table.insert_text_word("Text");
    table.insert_text_word("All");
    table.insert_text_word("Empty");
    table.insert_text_word("Is");
    table.insert_text_word("Has");
    table.insert_text_word("Make");
    table.insert_text_word("Not");
    table.insert_text_word("On");
    table.insert_text_word("Facing");
    table.insert_text_word("And");
    table.insert_text_word("You");
    table.insert_text_word("Win");
    table.insert_text_word("Push");
    table.insert_text_word("Stop");
    table.insert_text_word("Shift");
    table.insert_text_word("Move");
    table.insert_text_word("Sink");
    table.insert_text_word("Defeat");
    table.insert_text_word("Open");
    table.insert_text_word("Shut");
    table.insert_text_word("Swap");
    table.insert_text_word("Tele");
    table.insert_text_word("Float");
    table.insert_text_word("Word");
    table.insert_text_word("Select");
    table.insert_text_word("Path");
    table.insert_text_word("Level");

    table
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_level_word_recognition() {
        let mut table = ObjectTable::new();
        let level = table.insert_object_family("Level");
        let word = table.parse_word_atom("Level");
        assert_eq!(word, Some(Word::Noun(Noun::Object(level))));
    }

    #[test]
    fn test_level_in_default_table() {
        let table = default_object_table();
        assert!(table.id_of("Level").is_some());
    }

    #[test]
    fn test_text_level_in_default_table() {
        let table = default_object_table();
        assert!(table.id_of("text_Level").is_some());
    }

    #[test]
    fn test_level_parse_or_insert() {
        let mut table = ObjectTable::new();
        let word = table.parse_or_insert_word_atom("Level");
        let level = table.id_of("Level").unwrap();
        assert_eq!(word, Some(Word::Noun(Noun::Object(level))));
    }

    // --- ObjectTable basic operations ---

    #[test]
    fn object_table_insert_returns_same_id_for_duplicate() {
        let mut table = ObjectTable::new();
        let id1 = table.insert("Baba");
        let id2 = table.insert("Baba");
        assert_eq!(id1, id2);
    }

    #[test]
    fn object_table_insert_different_names_get_different_ids() {
        let mut table = ObjectTable::new();
        let a = table.insert("Baba");
        let b = table.insert("Flag");
        assert_ne!(a, b);
    }

    #[test]
    fn object_table_name_roundtrip() {
        let mut table = ObjectTable::new();
        let id = table.insert("Wall");
        assert_eq!(table.name(id), Some("Wall"));
    }

    #[test]
    fn object_table_id_of_returns_none_for_unknown() {
        let table = ObjectTable::new();
        assert_eq!(table.id_of("NonExistent"), None);
    }

    #[test]
    fn object_table_contains_name() {
        let mut table = ObjectTable::new();
        table.insert("Flag");
        assert!(table.contains_name("Flag"));
        assert!(!table.contains_name("NotHere"));
    }

    #[test]
    fn object_table_len_and_is_empty() {
        let mut table = ObjectTable::new();
        assert!(table.is_empty());
        assert_eq!(table.len(), 0);
        table.insert("A");
        assert!(!table.is_empty());
        assert_eq!(table.len(), 1);
    }

    #[test]
    fn object_table_get_returns_object() {
        let mut table = ObjectTable::new();
        let id = table.insert("Baba");
        let obj = table.get(id).unwrap();
        assert_eq!(obj.name, "Baba");
    }

    #[test]
    fn object_table_get_invalid_returns_none() {
        let table = ObjectTable::new();
        assert!(table.get(ObjectId(999)).is_none());
    }

    #[test]
    fn object_table_iter_enumerates_all() {
        let mut table = ObjectTable::new();
        table.insert("A");
        table.insert("B");
        let names: Vec<_> = table.iter().map(|(_, o)| o.name.clone()).collect();
        assert_eq!(names, vec!["A", "B"]);
    }

    // --- insert_object_family / insert_text_word ---

    #[test]
    fn insert_object_family_creates_text_variant() {
        let mut table = ObjectTable::new();
        let id = table.insert_object_family("Flag");
        assert!(table.id_of("Flag").is_some());
        assert!(table.id_of("text_Flag").is_some());
        assert_eq!(table.id_of("Flag"), Some(id));
    }

    #[test]
    fn insert_text_word_creates_text_prefixed() {
        let mut table = ObjectTable::new();
        let id = table.insert_text_word("Is");
        assert_eq!(table.name(id), Some("text_Is"));
    }

    #[test]
    fn insert_text_object_for_creates_text_version() {
        let mut table = ObjectTable::new();
        let flag = table.insert("Flag");
        let text_flag = table.insert_text_object_for(flag);
        assert!(text_flag.is_some());
        assert_eq!(table.name(text_flag.unwrap()), Some("text_Flag"));
    }

    #[test]
    fn insert_text_object_for_invalid_returns_none() {
        let mut table = ObjectTable::new();
        assert!(table.insert_text_object_for(ObjectId(999)).is_none());
    }

    // --- is_text_object / stripped_text_atom ---

    #[test]
    fn is_text_object_true_for_text_prefix() {
        let mut table = ObjectTable::new();
        let text_id = table.insert("text_Flag");
        assert!(table.is_text_object(text_id));
    }

    #[test]
    fn is_text_object_false_for_regular() {
        let mut table = ObjectTable::new();
        let id = table.insert("Flag");
        assert!(!table.is_text_object(id));
    }

    #[test]
    fn stripped_text_atom_strips_one_prefix() {
        let mut table = ObjectTable::new();
        let id = table.insert("text_Flag");
        assert_eq!(table.stripped_text_atom(id), Some("Flag"));
    }

    #[test]
    fn stripped_text_atom_strips_only_one_level() {
        let mut table = ObjectTable::new();
        let id = table.insert("text_text_Flag");
        assert_eq!(table.stripped_text_atom(id), Some("text_Flag"));
    }

    #[test]
    fn stripped_text_atom_returns_none_for_non_text() {
        let mut table = ObjectTable::new();
        let id = table.insert("Flag");
        assert_eq!(table.stripped_text_atom(id), None);
    }

    // --- parse_word_atom ---

    #[test]
    fn parse_word_atom_recognizes_keywords() {
        let table = ObjectTable::new();
        assert_eq!(table.parse_word_atom("Is"), Some(Word::Predicate(Predicate::Is)));
        assert_eq!(table.parse_word_atom("Has"), Some(Word::Predicate(Predicate::Has)));
        assert_eq!(table.parse_word_atom("Make"), Some(Word::Predicate(Predicate::Make)));
        assert_eq!(table.parse_word_atom("Not"), Some(Word::Modifier(Modifier::Not)));
        assert_eq!(table.parse_word_atom("And"), Some(Word::Connector(Connector::And)));
        assert_eq!(
            table.parse_word_atom("On"),
            Some(Word::ConditionPredicate(ConditionPredicate::On))
        );
        assert_eq!(
            table.parse_word_atom("Facing"),
            Some(Word::ConditionPredicate(ConditionPredicate::Facing))
        );
    }

    #[test]
    fn parse_word_atom_recognizes_classes() {
        let table = ObjectTable::new();
        assert_eq!(
            table.parse_word_atom("Text"),
            Some(Word::Noun(Noun::Class(ObjectClass::Text)))
        );
        assert_eq!(
            table.parse_word_atom("All"),
            Some(Word::Noun(Noun::Class(ObjectClass::All)))
        );
        assert_eq!(
            table.parse_word_atom("Empty"),
            Some(Word::Noun(Noun::Class(ObjectClass::Empty)))
        );
    }

    #[test]
    fn parse_word_atom_recognizes_properties() {
        let table = ObjectTable::new();
        assert_eq!(table.parse_word_atom("You"), Some(Word::Property(Property::You)));
        assert_eq!(table.parse_word_atom("Win"), Some(Word::Property(Property::Win)));
        assert_eq!(table.parse_word_atom("Push"), Some(Word::Property(Property::Push)));
        assert_eq!(table.parse_word_atom("Stop"), Some(Word::Property(Property::Stop)));
        assert_eq!(table.parse_word_atom("Sink"), Some(Word::Property(Property::Sink)));
        assert_eq!(table.parse_word_atom("Defeat"), Some(Word::Property(Property::Defeat)));
        assert_eq!(table.parse_word_atom("Float"), Some(Word::Property(Property::Float)));
        assert_eq!(table.parse_word_atom("Swap"), Some(Word::Property(Property::Swap)));
        assert_eq!(table.parse_word_atom("Tele"), Some(Word::Property(Property::Tele)));
        assert_eq!(table.parse_word_atom("Open"), Some(Word::Property(Property::Open)));
        assert_eq!(table.parse_word_atom("Shut"), Some(Word::Property(Property::Shut)));
        assert_eq!(table.parse_word_atom("Word"), Some(Word::Property(Property::Word)));
        assert_eq!(table.parse_word_atom("Select"), Some(Word::Property(Property::Select)));
        assert_eq!(table.parse_word_atom("Path"), Some(Word::Property(Property::Path)));
        assert_eq!(table.parse_word_atom("Shift"), Some(Word::Property(Property::Shift)));
        assert_eq!(table.parse_word_atom("Move"), Some(Word::Property(Property::Move)));
    }

    #[test]
    fn parse_word_atom_returns_none_for_unknown() {
        let table = ObjectTable::new();
        assert_eq!(table.parse_word_atom("UnknownThing"), None);
    }

    #[test]
    fn parse_word_atom_returns_noun_for_known_object() {
        let mut table = ObjectTable::new();
        let flag = table.insert("Flag");
        assert_eq!(table.parse_word_atom("Flag"), Some(Word::Noun(Noun::Object(flag))));
    }

    // --- parse_or_insert_word_atom ---

    #[test]
    fn parse_or_insert_word_atom_creates_unknown_object() {
        let mut table = ObjectTable::new();
        let word = table.parse_or_insert_word_atom("NewThing");
        assert!(matches!(word, Some(Word::Noun(Noun::Object(_)))));
        assert!(table.id_of("NewThing").is_some());
        assert!(table.id_of("text_NewThing").is_some());
    }

    // --- inherent_text_word / word_property_word ---

    #[test]
    fn inherent_text_word_resolves_text_object() {
        let mut table = ObjectTable::new();
        table.insert_object_family("Flag");
        let text_flag = table.id_of("text_Flag").unwrap();
        let word = table.inherent_text_word(text_flag);
        let flag = table.id_of("Flag").unwrap();
        assert_eq!(word, Some(Word::Noun(Noun::Object(flag))));
    }

    #[test]
    fn inherent_text_word_returns_none_for_non_text() {
        let mut table = ObjectTable::new();
        let id = table.insert("Flag");
        assert_eq!(table.inherent_text_word(id), None);
    }

    #[test]
    fn word_property_word_uses_object_name() {
        let mut table = ObjectTable::new();
        let flag = table.insert("Flag");
        let word = table.word_property_word(flag);
        assert_eq!(word, Some(Word::Noun(Noun::Object(flag))));
    }

    // --- NounPhrase ---

    #[test]
    fn noun_phrase_new_not_negated() {
        let np = NounPhrase::new(Noun::Class(ObjectClass::All));
        assert!(!np.negated);
        assert_eq!(np.noun, Noun::Class(ObjectClass::All));
    }

    #[test]
    fn noun_phrase_negated_is_negated() {
        let np = NounPhrase::negated(Noun::Object(ObjectId(0)));
        assert!(np.negated);
    }

    // --- Rule ---

    #[test]
    fn rule_new_defaults() {
        let rule = Rule::new(
            Noun::Object(ObjectId(0)),
            Predicate::Is,
            Complement::Property(Property::You),
        );
        assert!(!rule.subject_negated);
        assert!(!rule.complement_negated);
        assert!(rule.conditions.is_empty());
    }

    #[test]
    fn rule_applies_to_empty() {
        let rule = Rule::new(
            Noun::Class(ObjectClass::Empty),
            Predicate::Is,
            Complement::Property(Property::Stop),
        );
        assert!(rule.applies_to_empty());
    }

    #[test]
    fn rule_non_empty_noun_does_not_apply_to_empty() {
        let rule = Rule::new(
            Noun::Object(ObjectId(0)),
            Predicate::Is,
            Complement::Property(Property::Stop),
        );
        assert!(!rule.applies_to_empty());
    }

    #[test]
    fn rule_with_conditions_does_not_apply_to_empty() {
        let mut rule = Rule::new(
            Noun::Class(ObjectClass::Empty),
            Predicate::Is,
            Complement::Property(Property::Stop),
        );
        rule.conditions.push(RuleCondition::On {
            condition_negated: false,
            target: NounPhrase::new(Noun::Object(ObjectId(0))),
        });
        assert!(!rule.applies_to_empty());
    }

    #[test]
    fn rule_subject_matches_object() {
        let mut table = ObjectTable::new();
        let flag = table.insert_object_family("Flag");
        let baba = table.insert_object_family("Baba");
        let rule = Rule::new(
            Noun::Object(flag),
            Predicate::Is,
            Complement::Property(Property::Win),
        );
        assert!(rule.subject_matches_object(&table, flag));
        assert!(!rule.subject_matches_object(&table, baba));
    }

    // --- Rules collection ---

    #[test]
    fn rules_add_and_count() {
        let mut rules = Rules::new();
        let noun = Noun::Object(ObjectId(0));
        rules.add(noun, Predicate::Is, Complement::Property(Property::You));
        rules.add(noun, Predicate::Is, Complement::Property(Property::You));
        let rule = Rule::new(noun, Predicate::Is, Complement::Property(Property::You));
        assert_eq!(rules.rule_count(rule), 2);
    }

    #[test]
    fn rules_add_object_property() {
        let mut rules = Rules::new();
        let id = ObjectId(5);
        rules.add_object_property(id, Property::Win);
        let rule = Rule::new(
            Noun::Object(id),
            Predicate::Is,
            Complement::Property(Property::Win),
        );
        assert_eq!(rules.rule_count(rule), 1);
    }

    #[test]
    fn rules_add_class_property() {
        let mut rules = Rules::new();
        rules.add_class_property(ObjectClass::Text, Property::Push);
        assert!(rules.class_has_property(ObjectClass::Text, Property::Push));
    }

    #[test]
    fn rules_object_has_explicit_property() {
        let mut rules = Rules::new();
        let id = ObjectId(1);
        rules.add_object_property(id, Property::You);
        assert!(rules.object_has_explicit_property(id, Property::You));
        assert!(!rules.object_has_explicit_property(id, Property::Win));
    }

    #[test]
    fn rules_class_has_property_false_when_absent() {
        let rules = Rules::new();
        assert!(!rules.class_has_property(ObjectClass::Text, Property::Push));
    }

    #[test]
    fn rules_object_has_property_inherits_text_class() {
        let mut table = ObjectTable::new();
        let text_flag = table.insert("text_Flag");
        let mut rules = Rules::new();
        rules.add_class_property(ObjectClass::Text, Property::Push);
        assert!(rules.object_has_property(&table, text_flag, Property::Push));
    }

    #[test]
    fn rules_object_has_property_text_class_does_not_grant_word() {
        let mut table = ObjectTable::new();
        let text_flag = table.insert("text_Flag");
        let mut rules = Rules::new();
        rules.add_class_property(ObjectClass::Text, Property::Word);
        assert!(!rules.object_has_property(&table, text_flag, Property::Word));
    }

    #[test]
    fn rules_negative_complement_cancels_property() {
        let mut table = ObjectTable::new();
        let flag = table.insert("Flag");
        let mut rules = Rules::new();
        rules.add_object_property(flag, Property::You);
        let mut neg_rule = Rule::new(
            Noun::Object(flag),
            Predicate::Is,
            Complement::Property(Property::You),
        );
        neg_rule.complement_negated = true;
        rules.add_rule(neg_rule);
        assert!(!rules.object_has_property(&table, flag, Property::You));
    }

    #[test]
    fn rules_merge_from_combines() {
        let mut a = Rules::new();
        let mut b = Rules::new();
        let id = ObjectId(0);
        a.add_object_property(id, Property::You);
        b.add_object_property(id, Property::Win);
        let changed = a.merge_from(&b);
        assert!(changed);
        assert!(a.object_has_explicit_property(id, Property::You));
        assert!(a.object_has_explicit_property(id, Property::Win));
    }

    #[test]
    fn rules_merge_from_empty_returns_false() {
        let mut a = Rules::new();
        let id = ObjectId(0);
        a.add_object_property(id, Property::You);
        let b = Rules::new();
        assert!(!a.merge_from(&b));
    }

    #[test]
    fn rules_empty_has_property() {
        let mut rules = Rules::new();
        rules.add(
            Noun::Class(ObjectClass::Empty),
            Predicate::Is,
            Complement::Property(Property::Stop),
        );
        assert!(rules.empty_has_property(Property::Stop));
        assert!(!rules.empty_has_property(Property::Win));
    }

    #[test]
    fn rules_empty_has_property_negated() {
        let mut rules = Rules::new();
        rules.add(
            Noun::Class(ObjectClass::Empty),
            Predicate::Is,
            Complement::Property(Property::Stop),
        );
        let mut neg = Rule::new(
            Noun::Class(ObjectClass::Empty),
            Predicate::Is,
            Complement::Property(Property::Stop),
        );
        neg.complement_negated = true;
        rules.add_rule(neg);
        assert!(!rules.empty_has_property(Property::Stop));
    }

    #[test]
    fn rules_iter_returns_all_distinct_rules() {
        let mut rules = Rules::new();
        let id = ObjectId(0);
        rules.add_object_property(id, Property::You);
        rules.add_object_property(id, Property::Win);
        rules.add_object_property(id, Property::You);
        let count = rules.iter().count();
        assert_eq!(count, 2);
    }

    // --- Object ---

    #[test]
    fn object_new_stores_name() {
        let obj = Object::new("Baba");
        assert_eq!(obj.name, "Baba");
    }

    // --- default_object_table ---

    #[test]
    fn default_table_has_core_objects() {
        let table = default_object_table();
        assert!(table.id_of("Baba").is_some());
        assert!(table.id_of("Flag").is_some());
        assert!(table.id_of("Wall").is_some());
        assert!(table.id_of("Box").is_some());
        assert!(table.id_of("Cursor").is_some());
        assert!(table.id_of("Line").is_some());
    }

    #[test]
    fn default_table_has_text_words() {
        let table = default_object_table();
        assert!(table.id_of("text_Is").is_some());
        assert!(table.id_of("text_You").is_some());
        assert!(table.id_of("text_Win").is_some());
        assert!(table.id_of("text_Push").is_some());
        assert!(table.id_of("text_Not").is_some());
        assert!(table.id_of("text_And").is_some());
        assert!(table.id_of("text_On").is_some());
        assert!(table.id_of("text_Facing").is_some());
    }

    // --- noun_phrase matching helpers ---

    #[test]
    fn noun_phrase_matches_source_exact_object() {
        let mut table = ObjectTable::new();
        let flag = table.insert_object_family("Flag");
        let baba = table.insert_object_family("Baba");
        let phrase = NounPhrase::new(Noun::Object(flag));
        assert!(noun_phrase_matches_source_object(&table, flag, &phrase));
        assert!(!noun_phrase_matches_source_object(&table, baba, &phrase));
    }

    #[test]
    fn noun_phrase_text_class_matches_text_objects() {
        let mut table = ObjectTable::new();
        let flag = table.insert_object_family("Flag");
        let text_flag = table.id_of("text_Flag").unwrap();
        let phrase = NounPhrase::new(Noun::Class(ObjectClass::Text));
        assert!(noun_phrase_matches_source_object(&table, text_flag, &phrase));
        assert!(!noun_phrase_matches_source_object(&table, flag, &phrase));
    }

    #[test]
    fn noun_phrase_all_class_matches_non_text_non_level() {
        let mut table = ObjectTable::new();
        let flag = table.insert_object_family("Flag");
        let text_flag = table.id_of("text_Flag").unwrap();
        let phrase = NounPhrase::new(Noun::Class(ObjectClass::All));
        assert!(noun_phrase_matches_source_object(&table, flag, &phrase));
        assert!(!noun_phrase_matches_source_object(&table, text_flag, &phrase));
    }

    #[test]
    fn noun_phrase_empty_never_matches_source_object() {
        let mut table = ObjectTable::new();
        let flag = table.insert_object_family("Flag");
        let phrase = NounPhrase::new(Noun::Class(ObjectClass::Empty));
        assert!(!noun_phrase_matches_source_object(&table, flag, &phrase));
    }

    #[test]
    fn noun_phrase_empty_source_matching() {
        assert!(super::noun_phrase_matches_empty_source(&NounPhrase::new(
            Noun::Class(ObjectClass::Empty)
        )));
        assert!(super::noun_phrase_matches_empty_source(&NounPhrase::negated(
            Noun::Class(ObjectClass::All)
        )));
        assert!(!super::noun_phrase_matches_empty_source(&NounPhrase::new(
            Noun::Object(ObjectId(0))
        )));
    }

    // --- condition_matches ---

    #[test]
    fn condition_on_matches_when_target_present() {
        use crate::board::Board;
        let mut table = ObjectTable::new();
        let flag = table.insert_object_family("Flag");
        let baba = table.insert_object_family("Baba");
        let mut board = Board::new(2, 1);
        board.add(0, 0, flag);
        board.add(0, 0, baba);

        let condition = RuleCondition::On {
            condition_negated: false,
            target: NounPhrase::new(Noun::Object(baba)),
        };
        assert!(condition_matches(Some(&board), &table, flag, 0, 0, &condition));
    }

    #[test]
    fn condition_on_negated_matches_when_target_absent() {
        use crate::board::Board;
        let mut table = ObjectTable::new();
        let flag = table.insert_object_family("Flag");
        let baba = table.insert_object_family("Baba");
        let mut board = Board::new(2, 1);
        board.add(0, 0, flag);

        let condition = RuleCondition::On {
            condition_negated: true,
            target: NounPhrase::new(Noun::Object(baba)),
        };
        assert!(condition_matches(Some(&board), &table, flag, 0, 0, &condition));
    }

    #[test]
    fn condition_returns_false_without_board() {
        let table = ObjectTable::new();
        let condition = RuleCondition::On {
            condition_negated: false,
            target: NounPhrase::new(Noun::Object(ObjectId(0))),
        };
        assert!(!condition_matches(None, &table, ObjectId(0), 0, 0, &condition));
    }

    #[test]
    fn condition_facing_matches_object_in_facing_direction() {
        use crate::board::{Board, BoardObject, Direction};
        let mut table = ObjectTable::new();
        let flag = table.insert_object_family("Flag");
        let wall = table.insert_object_family("Wall");

        let mut board = Board::new(3, 1);
        board.add_with_direction(0, 0, flag, Direction::Right);
        board.add(1, 0, wall);

        let condition = RuleCondition::Facing {
            condition_negated: false,
            target: NounPhrase::new(Noun::Object(wall)),
        };
        assert!(condition_matches(Some(&board), &table, flag, 0, 0, &condition));
    }

    // --- Rule applies_to_object_at ---

    #[test]
    fn rule_applies_to_object_at_with_condition() {
        use crate::board::Board;
        let mut table = ObjectTable::new();
        let flag = table.insert_object_family("Flag");
        let baba = table.insert_object_family("Baba");
        let mut board = Board::new(2, 1);
        board.add(0, 0, flag);
        board.add(0, 0, baba);

        let mut rule = Rule::new(
            Noun::Object(flag),
            Predicate::Is,
            Complement::Property(Property::Win),
        );
        rule.conditions.push(RuleCondition::On {
            condition_negated: false,
            target: NounPhrase::new(Noun::Object(baba)),
        });
        assert!(rule.applies_to_object_at(Some(&board), &table, flag, 0, 0));
    }

    #[test]
    fn rule_does_not_apply_when_condition_fails() {
        use crate::board::Board;
        let mut table = ObjectTable::new();
        let flag = table.insert_object_family("Flag");
        let baba = table.insert_object_family("Baba");
        let mut board = Board::new(2, 1);
        board.add(0, 0, flag);

        let mut rule = Rule::new(
            Noun::Object(flag),
            Predicate::Is,
            Complement::Property(Property::Win),
        );
        rule.conditions.push(RuleCondition::On {
            condition_negated: false,
            target: NounPhrase::new(Noun::Object(baba)),
        });
        assert!(!rule.applies_to_object_at(Some(&board), &table, flag, 0, 0));
    }
}
