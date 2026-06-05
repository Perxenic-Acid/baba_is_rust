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

                transformed.extend(unique_targets.into_iter().filter_map(|target| {
                    let RuleTarget::Object(id) = target else {
                        return None;
                    };

                    Some(BoardObject {
                        id,
                        direction: object.direction,
                        level_entry: object.level_entry,
                    })
                }));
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

                    board.add_object(
                        x,
                        y,
                        BoardObject {
                            id: target,
                            direction: object.direction,
                            level_entry: None,
                        },
                    );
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
            BoardObject {
                id: target,
                direction: destroyed.direction,
                level_entry: None,
            },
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
