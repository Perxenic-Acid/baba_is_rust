use crate::board::{Board, BoardObject, Direction};
use crate::grammar::try_derive_rules;
use crate::object::{ObjectId, ObjectTable, Property, Rules};

use super::rule_effects::{
    apply_defeat, apply_make, apply_open_shut, apply_sink, apply_transformations,
    spawn_has_for_destroyed, tele_branches,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControlInput {
    Up,
    Down,
    Left,
    Right,
    Wait,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TurnStatus {
    Continue,
    Won,
    LostNoYou,
    InfiniteLoop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettlementPhase {
    BeforeMove,
    AfterMove,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnResult {
    pub board: Board,
    pub status: TurnStatus,
    pub win_phase: Option<SettlementPhase>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ObjectInstance {
    object: BoardObject,
    x: usize,
    y: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MovePlan {
    object: BoardObject,
    x: usize,
    y: usize,
    direction: Direction,
}

#[derive(Debug, Clone, Default)]
struct MoveContext {
    active_ids: Vec<ObjectId>,
}

impl MoveContext {
    fn active(plans: &[MovePlan]) -> Self {
        Self {
            active_ids: plans.iter().map(|plan| plan.object.id).collect(),
        }
    }

    fn is_active(&self, id: ObjectId) -> bool {
        self.active_ids.contains(&id)
    }
}

impl ControlInput {
    fn direction(self) -> Option<Direction> {
        match self {
            Self::Up => Some(Direction::Up),
            Self::Down => Some(Direction::Down),
            Self::Left => Some(Direction::Left),
            Self::Right => Some(Direction::Right),
            Self::Wait => None,
        }
    }
}

pub fn step(board: &Board, table: &mut ObjectTable, input: ControlInput) -> TurnResult {
    step_with_level_entries(board, table, input, &[])
}

pub fn step_with_level_entries(
    board: &Board,
    table: &mut ObjectTable,
    input: ControlInput,
    level_entry_ids: &[ObjectId],
) -> TurnResult {
    step_branches_with_level_entries(board, table, input, level_entry_ids)
        .into_iter()
        .next()
        .expect("step must produce at least one branch")
}

pub fn step_branches_with_level_entries(
    board: &Board,
    table: &mut ObjectTable,
    input: ControlInput,
    level_entry_ids: &[ObjectId],
) -> Vec<TurnResult> {
    let before_rules = match try_derive_rules(board, table) {
        Ok(rules) => rules,
        Err(_) => return vec![infinite_loop_result(board)],
    };
    if level_is_win(table, &before_rules) {
        return vec![TurnResult {
            board: board.clone(),
            status: TurnStatus::Won,
            win_phase: Some(SettlementPhase::BeforeMove),
        }];
    }

    let mut next = apply_you_movement(board, table, &before_rules, input);
    apply_select_movement(&mut next, table, &before_rules, input, level_entry_ids);
    apply_move_movement(&mut next, table, &before_rules);
    apply_shift_movement(&mut next, table, &before_rules);

    let after_move_rules = match try_derive_rules(&next, table) {
        Ok(rules) => rules,
        Err(_) => return vec![infinite_loop_result(&next)],
    };
    apply_transformations(&mut next, table, &after_move_rules);

    let after_transform_rules = match try_derive_rules(&next, table) {
        Ok(rules) => rules,
        Err(_) => return vec![infinite_loop_result(&next)],
    };
    let tele_boards = tele_branches(&next, table, &after_transform_rules);
    let mut results = Vec::new();

    for mut next in tele_boards {
        settle_branch(&mut next, table, &mut results);
    }

    results
}

fn settle_branch(board: &mut Board, table: &mut ObjectTable, results: &mut Vec<TurnResult>) {
    let after_tele_rules = match try_derive_rules(board, table) {
        Ok(rules) => rules,
        Err(_) => {
            push_unique_result(results, infinite_loop_result(board));
            return;
        }
    };
    apply_sink(board, table, &after_tele_rules);

    let after_sink_rules = match try_derive_rules(board, table) {
        Ok(rules) => rules,
        Err(_) => {
            push_unique_result(results, infinite_loop_result(board));
            return;
        }
    };
    apply_defeat(board, table, &after_sink_rules);

    let after_defeat_rules = match try_derive_rules(board, table) {
        Ok(rules) => rules,
        Err(_) => {
            push_unique_result(results, infinite_loop_result(board));
            return;
        }
    };
    apply_open_shut(board, table, &after_defeat_rules);

    let after_open_shut_rules = match try_derive_rules(board, table) {
        Ok(rules) => rules,
        Err(_) => {
            push_unique_result(results, infinite_loop_result(board));
            return;
        }
    };
    apply_make(board, table, &after_open_shut_rules);

    let after_settlement_rules = match try_derive_rules(board, table) {
        Ok(rules) => rules,
        Err(_) => {
            push_unique_result(results, infinite_loop_result(board));
            return;
        }
    };

    let result = if level_is_win(table, &after_settlement_rules)
        || has_you_win_overlap(board, table, &after_settlement_rules)
    {
        TurnResult {
            board: board.clone(),
            status: TurnStatus::Won,
            win_phase: Some(SettlementPhase::AfterMove),
        }
    } else {
        let status = if has_property_object(board, table, &after_settlement_rules, Property::You) {
            TurnStatus::Continue
        } else if has_property_object(board, table, &after_settlement_rules, Property::Select) {
            TurnStatus::Continue
        } else {
            TurnStatus::LostNoYou
        };

        TurnResult {
            board: board.clone(),
            status,
            win_phase: None,
        }
    };

    push_unique_result(results, result);
}

fn infinite_loop_result(board: &Board) -> TurnResult {
    TurnResult {
        board: board.clone(),
        status: TurnStatus::InfiniteLoop,
        win_phase: None,
    }
}

fn push_unique_result(results: &mut Vec<TurnResult>, result: TurnResult) {
    if !results.contains(&result) {
        results.push(result);
    }
}

fn level_is_win(table: &ObjectTable, rules: &Rules) -> bool {
    table
        .id_of("Level")
        .is_some_and(|level| rules.object_has_property(table, level, Property::Win))
}

fn apply_you_movement(
    board: &Board,
    table: &mut ObjectTable,
    rules: &Rules,
    input: ControlInput,
) -> Board {
    let Some(direction) = input.direction() else {
        return board.clone();
    };

    let mut next = board.clone();

    for instance in
        object_instances_with_property_in_direction(board, table, rules, Property::You, direction)
    {
        move_object(
            &mut next,
            table,
            rules,
            instance.object,
            instance.x,
            instance.y,
            direction,
            &MoveContext::default(),
        );
    }

    next
}

fn apply_shift_movement(board: &mut Board, table: &mut ObjectTable, rules: &Rules) {
    let start = board.clone();
    let shifts = object_instances_with_property(&start, table, rules, Property::Shift);
    let mut shifted = Vec::new();

    for shift in shifts {
        let Some(cell) = start.get(shift.x, shift.y) else {
            continue;
        };

        shifted.extend(
            cell.objects
                .iter()
                .copied()
                .filter(|object| {
                    object.id != shift.object.id
                        && objects_share_float_layer(
                            &start,
                            table,
                            rules,
                            shift.object,
                            *object,
                            shift.x,
                            shift.y,
                        )
                })
                .map(|object| MovePlan {
                    object,
                    x: shift.x,
                    y: shift.y,
                    direction: shift.object.direction,
                }),
        );
    }

    let context = MoveContext::active(&shifted);

    for instance in shifted {
        move_object(
            board,
            table,
            rules,
            instance.object,
            instance.x,
            instance.y,
            instance.direction,
            &context,
        );
    }
}

fn apply_move_movement(board: &mut Board, table: &mut ObjectTable, rules: &Rules) {
    let start = board.clone();
    let mut movers = object_instances_with_property(&start, table, rules, Property::Move)
        .into_iter()
        .map(|instance| MovePlan {
            object: instance.object,
            x: instance.x,
            y: instance.y,
            direction: instance.object.direction,
        })
        .collect::<Vec<_>>();

    movers.sort_by_key(|instance| movement_order_key(instance.x, instance.y, instance.direction));
    let context = MoveContext::active(&movers);

    for instance in movers {
        if !move_object(
            board,
            table,
            rules,
            instance.object,
            instance.x,
            instance.y,
            instance.direction,
            &context,
        ) {
            let mut reversed = instance.object;
            reversed.direction = instance.direction.opposite();

            if turn_object_around(board, instance.x, instance.y, instance.object) {
                move_object(
                    board,
                    table,
                    rules,
                    reversed,
                    instance.x,
                    instance.y,
                    reversed.direction,
                    &context,
                );
            }
        }
    }
}

fn apply_select_movement(
    board: &mut Board,
    table: &mut ObjectTable,
    rules: &Rules,
    input: ControlInput,
    level_entry_ids: &[ObjectId],
) {
    let Some(direction) = input.direction() else {
        return;
    };

    let start = board.clone();

    for instance in object_instances_with_property_in_direction(
        &start,
        table,
        rules,
        Property::Select,
        direction,
    ) {
        move_select_object(
            board,
            table,
            rules,
            instance.object,
            instance.x,
            instance.y,
            direction,
            level_entry_ids,
            &start,
        );
    }
}

fn move_select_object(
    board: &mut Board,
    table: &ObjectTable,
    rules: &Rules,
    mut object: BoardObject,
    x: usize,
    y: usize,
    direction: Direction,
    level_entry_ids: &[ObjectId],
    start: &Board,
) -> bool {
    let Some((to_x, to_y)) = destination(start, x, y, direction) else {
        return false;
    };

    if !select_destination_is_open(start, table, rules, to_x, to_y, level_entry_ids) {
        return false;
    }

    if board.take_object(x, y, object).is_none() {
        return false;
    }

    object.direction = direction;
    board.add_object(to_x, to_y, object)
}

fn select_destination_is_open(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    x: usize,
    y: usize,
    _level_entry_ids: &[ObjectId],
) -> bool {
    let Some(cell) = board.get(x, y) else {
        return false;
    };

    let level_id = table.id_of("Level");

    cell.objects.iter().any(|object| {
        rules.object_has_property_at(board, table, object.id, x, y, Property::Path)
            || Some(object.id) == level_id
            || object.level_entry.is_some()
    }) || (cell.objects.is_empty() && rules.empty_has_property(Property::Path))
}

fn move_object(
    board: &mut Board,
    table: &mut ObjectTable,
    rules: &Rules,
    mut object: BoardObject,
    x: usize,
    y: usize,
    direction: Direction,
    context: &MoveContext,
) -> bool {
    let Some((to_x, to_y)) = destination(board, x, y, direction) else {
        return false;
    };

    if try_open_shut_collision(board, table, rules, object, x, y, to_x, to_y) {
        return true;
    }

    if has_swap_interaction(board, table, rules, object.id, to_x, to_y) {
        return swap_object(board, table, rules, object, x, y, to_x, to_y, direction);
    }

    if !push_cell(board, table, rules, to_x, to_y, direction, context) {
        return false;
    }

    if has_stop_object_at(board, table, rules, to_x, to_y, context) {
        return false;
    }

    if board.take_object(x, y, object).is_none() {
        return false;
    }

    object.direction = direction;
    board.add_object(to_x, to_y, object)
}

fn push_cell(
    board: &mut Board,
    table: &mut ObjectTable,
    rules: &Rules,
    x: usize,
    y: usize,
    direction: Direction,
    context: &MoveContext,
) -> bool {
    let pushers = push_objects_at(board, table, rules, x, y, context);

    if pushers.is_empty() {
        return true;
    }

    let Some((to_x, to_y)) = destination(board, x, y, direction) else {
        return false;
    };

    let mut pushers_without_open_shut = Vec::new();

    for object in pushers {
        if !try_open_shut_collision(board, table, rules, object, x, y, to_x, to_y) {
            pushers_without_open_shut.push(object);
        }
    }

    if pushers_without_open_shut.is_empty() {
        return true;
    }

    if !push_cell(board, table, rules, to_x, to_y, direction, context) {
        return false;
    }

    if has_stop_object_at(board, table, rules, to_x, to_y, context) {
        return false;
    }

    for mut object in pushers_without_open_shut {
        if has_swap_interaction(board, table, rules, object.id, to_x, to_y) {
            if !swap_object(board, table, rules, object, x, y, to_x, to_y, direction) {
                return false;
            }

            continue;
        }

        let removed = board.take_object(x, y, object);
        debug_assert!(removed.is_some());
        object.direction = direction;
        board.add_object(to_x, to_y, object);
    }

    true
}

fn push_objects_at(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    x: usize,
    y: usize,
    context: &MoveContext,
) -> Vec<BoardObject> {
    board
        .get(x, y)
        .map(|cell| {
            cell.objects
                .iter()
                .copied()
                .filter(|object| {
                    rules.object_has_property_at(board, table, object.id, x, y, Property::Push)
                        && !rules.object_has_property_at(
                            board,
                            table,
                            object.id,
                            x,
                            y,
                            Property::Swap,
                        )
                        && !context.is_active(object.id)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn has_stop_object_at(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    x: usize,
    y: usize,
    context: &MoveContext,
) -> bool {
    board
        .get(x, y)
        .map(|cell| {
            if cell.objects.is_empty() && rules.empty_has_property(Property::Stop) {
                return true;
            }

            cell.objects.iter().any(|object| {
                rules.object_has_property_at(board, table, object.id, x, y, Property::Stop)
                    && !rules.object_has_property_at(board, table, object.id, x, y, Property::Swap)
                    && !context.is_active(object.id)
            })
        })
        .unwrap_or(false)
}

fn try_open_shut_collision(
    board: &mut Board,
    table: &mut ObjectTable,
    rules: &Rules,
    object: BoardObject,
    x: usize,
    y: usize,
    to_x: usize,
    to_y: usize,
) -> bool {
    let targets = open_shut_targets(board, table, rules, object, x, y, to_x, to_y);

    if targets.is_empty() {
        return false;
    }

    let Some(removed_moving) = board.take_object(x, y, object) else {
        return false;
    };

    let mut destroyed = vec![removed_moving];

    for target in targets {
        let removed = board.take_object(to_x, to_y, target);
        debug_assert!(removed.is_some());

        if let Some(removed) = removed {
            destroyed.push(removed);
        }
    }

    for removed in destroyed {
        spawn_has_for_destroyed(board, table, rules, to_x, to_y, removed);
    }

    true
}

fn open_shut_targets(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    moving: BoardObject,
    from_x: usize,
    from_y: usize,
    to_x: usize,
    to_y: usize,
) -> Vec<BoardObject> {
    let moving_open =
        rules.object_has_property_at(board, table, moving.id, from_x, from_y, Property::Open);
    let moving_shut =
        rules.object_has_property_at(board, table, moving.id, from_x, from_y, Property::Shut);

    if !moving_open && !moving_shut {
        return Vec::new();
    }

    let Some(cell) = board.get(to_x, to_y) else {
        return Vec::new();
    };

    cell.objects
        .iter()
        .copied()
        .filter(|object| {
            if !objects_share_float_layer_at_positions(
                board, table, rules, moving, from_x, from_y, *object, to_x, to_y,
            ) {
                return false;
            }

            (moving_open
                && rules.object_has_property_at(
                    board,
                    table,
                    object.id,
                    to_x,
                    to_y,
                    Property::Shut,
                ))
                || (moving_shut
                    && rules.object_has_property_at(
                        board,
                        table,
                        object.id,
                        to_x,
                        to_y,
                        Property::Open,
                    ))
        })
        .collect()
}

fn has_swap_interaction(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    moving_id: ObjectId,
    to_x: usize,
    to_y: usize,
) -> bool {
    !swap_targets(board, table, rules, moving_id, to_x, to_y).is_empty()
}

fn swap_object(
    board: &mut Board,
    table: &ObjectTable,
    rules: &Rules,
    mut object: BoardObject,
    x: usize,
    y: usize,
    to_x: usize,
    to_y: usize,
    direction: Direction,
) -> bool {
    let targets = swap_targets(board, table, rules, object.id, to_x, to_y);

    if targets.is_empty() {
        return false;
    }

    if board.take_object(x, y, object).is_none() {
        return false;
    }

    for target in &targets {
        let removed = board.take_object(to_x, to_y, *target);
        debug_assert!(removed.is_some());
    }

    object.direction = direction;
    board.add_object(to_x, to_y, object);

    for target in targets {
        board.add_object(x, y, target);
    }

    true
}

fn swap_targets(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    moving_id: ObjectId,
    to_x: usize,
    to_y: usize,
) -> Vec<BoardObject> {
    let Some(cell) = board.get(to_x, to_y) else {
        return Vec::new();
    };

    if rules.object_has_property(table, moving_id, Property::Swap) {
        return cell.objects.clone();
    }

    cell.objects
        .iter()
        .copied()
        .filter(|object| {
            rules.object_has_property_at(board, table, object.id, to_x, to_y, Property::Swap)
        })
        .collect()
}

fn destination(board: &Board, x: usize, y: usize, direction: Direction) -> Option<(usize, usize)> {
    let (dx, dy) = direction.delta();
    let next_x = x.checked_add_signed(dx)?;
    let next_y = y.checked_add_signed(dy)?;

    board.index(next_x, next_y).map(|_| (next_x, next_y))
}

fn turn_object_around(board: &mut Board, x: usize, y: usize, object: BoardObject) -> bool {
    let Some(cell) = board.get_mut(x, y) else {
        return false;
    };
    let Some(index) = cell
        .objects
        .iter()
        .position(|placed| placed.same_instance(object))
        .or_else(|| cell.objects.iter().position(|placed| *placed == object))
    else {
        return false;
    };

    cell.objects[index].direction = cell.objects[index].direction.opposite();
    true
}

fn has_you_win_overlap(board: &Board, table: &ObjectTable, rules: &Rules) -> bool {
    if rules.empty_has_property(Property::You)
        && rules.empty_has_property(Property::Win)
        && has_empty_cell(board)
    {
        return true;
    }

    for y in 0..board.height {
        for x in 0..board.width {
            let Some(cell) = board.get(x, y) else {
                continue;
            };

            let you_objects = cell
                .objects
                .iter()
                .copied()
                .filter(|object| {
                    rules.object_has_property_at(board, table, object.id, x, y, Property::You)
                })
                .collect::<Vec<_>>();
            let win_objects = cell
                .objects
                .iter()
                .copied()
                .filter(|object| {
                    rules.object_has_property_at(board, table, object.id, x, y, Property::Win)
                })
                .collect::<Vec<_>>();

            if you_objects.iter().any(|you| {
                win_objects
                    .iter()
                    .any(|win| objects_share_float_layer(board, table, rules, *you, *win, x, y))
            }) {
                return true;
            }
        }
    }

    false
}

fn has_property_object(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    property: Property,
) -> bool {
    if rules.empty_has_property(property) && has_empty_cell(board) {
        return true;
    }

    for y in 0..board.height {
        for x in 0..board.width {
            let Some(cell) = board.get(x, y) else {
                continue;
            };

            if cell
                .objects
                .iter()
                .any(|object| rules.object_has_property_at(board, table, object.id, x, y, property))
            {
                return true;
            }
        }
    }

    false
}

fn has_empty_cell(board: &Board) -> bool {
    board.cells.iter().any(|cell| cell.objects.is_empty())
}

fn object_is_float_at(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    object: BoardObject,
    x: usize,
    y: usize,
) -> bool {
    rules.object_has_property_at(board, table, object.id, x, y, Property::Float)
}

fn objects_share_float_layer(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    a: BoardObject,
    b: BoardObject,
    x: usize,
    y: usize,
) -> bool {
    object_is_float_at(board, table, rules, a, x, y)
        == object_is_float_at(board, table, rules, b, x, y)
}

fn objects_share_float_layer_at_positions(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    a: BoardObject,
    ax: usize,
    ay: usize,
    b: BoardObject,
    bx: usize,
    by: usize,
) -> bool {
    object_is_float_at(board, table, rules, a, ax, ay)
        == object_is_float_at(board, table, rules, b, bx, by)
}

fn object_instances_with_property(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    property: Property,
) -> Vec<ObjectInstance> {
    let mut instances = Vec::new();

    for y in 0..board.height {
        for x in 0..board.width {
            let Some(cell) = board.get(x, y) else {
                continue;
            };

            for &object in &cell.objects {
                if rules.object_has_property_at(board, table, object.id, x, y, property) {
                    instances.push(ObjectInstance { object, x, y });
                }
            }
        }
    }

    instances
}

fn object_instances_with_property_in_direction(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    property: Property,
    direction: Direction,
) -> Vec<ObjectInstance> {
    let mut instances = object_instances_with_property(board, table, rules, property);

    instances.sort_by_key(|instance| movement_order_key(instance.x, instance.y, direction));

    instances
}

fn movement_order_key(x: usize, y: usize, direction: Direction) -> (usize, usize) {
    match direction {
        Direction::Right => (y, usize::MAX - x),
        Direction::Left => (y, x),
        Direction::Down => (usize::MAX - y, x),
        Direction::Up => (y, x),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::default_object_table;

    fn add_baba_is_you(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Baba").unwrap());
        board.add(1, y, table.id_of("text_Is").unwrap());
        board.add(2, y, table.id_of("text_You").unwrap());
    }

    fn add_baba_is_float(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Baba").unwrap());
        board.add(1, y, table.id_of("text_Is").unwrap());
        board.add(2, y, table.id_of("text_Float").unwrap());
    }

    fn add_flag_is_win(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Flag").unwrap());
        board.add(1, y, table.id_of("text_Is").unwrap());
        board.add(2, y, table.id_of("text_Win").unwrap());
    }

    fn add_flag_is_float(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Flag").unwrap());
        board.add(1, y, table.id_of("text_Is").unwrap());
        board.add(2, y, table.id_of("text_Float").unwrap());
    }

    fn add_wall_is_stop(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Wall").unwrap());
        board.add(1, y, table.id_of("text_Is").unwrap());
        board.add(2, y, table.id_of("text_Stop").unwrap());
    }

    fn add_belt_is_shift(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Belt").unwrap());
        board.add(1, y, table.id_of("text_Is").unwrap());
        board.add(2, y, table.id_of("text_Shift").unwrap());
    }

    fn add_baba_is_move(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Baba").unwrap());
        board.add(1, y, table.id_of("text_Is").unwrap());
        board.add(2, y, table.id_of("text_Move").unwrap());
    }

    fn add_water_is_sink(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Water").unwrap());
        board.add(1, y, table.id_of("text_Is").unwrap());
        board.add(2, y, table.id_of("text_Sink").unwrap());
    }

    fn add_skull_is_defeat(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Skull").unwrap());
        board.add(1, y, table.id_of("text_Is").unwrap());
        board.add(2, y, table.id_of("text_Defeat").unwrap());
    }

    fn add_rock_is_swap(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Rock").unwrap());
        board.add(1, y, table.id_of("text_Is").unwrap());
        board.add(2, y, table.id_of("text_Swap").unwrap());
    }

    fn add_box_is_tele(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Box").unwrap());
        board.add(1, y, table.id_of("text_Is").unwrap());
        board.add(2, y, table.id_of("text_Tele").unwrap());
    }

    fn add_baba_is_open(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Baba").unwrap());
        board.add(1, y, table.id_of("text_Is").unwrap());
        board.add(2, y, table.id_of("text_Open").unwrap());
    }

    fn add_door_is_shut(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Door").unwrap());
        board.add(1, y, table.id_of("text_Is").unwrap());
        board.add(2, y, table.id_of("text_Shut").unwrap());
    }

    fn add_baba_has_flag(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Baba").unwrap());
        board.add(1, y, table.id_of("text_Has").unwrap());
        board.add(2, y, table.id_of("text_Flag").unwrap());
    }

    fn add_baba_make_flag(board: &mut Board, table: &ObjectTable, y: usize) {
        board.add(0, y, table.id_of("text_Baba").unwrap());
        board.add(1, y, table.id_of("text_Make").unwrap());
        board.add(2, y, table.id_of("text_Flag").unwrap());
    }

    #[test]
    fn level_is_win_wins_before_movement() {
        let mut table = default_object_table();
        let board = crate::draw! { &mut table;
            |tLevel|tIs|tWin|..|,
            |..|,
        };

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Won);
        assert_eq!(result.win_phase, Some(SettlementPhase::BeforeMove));
        assert_eq!(result.board, board);
    }

    #[test]
    fn you_object_moves_on_direction_input() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();

        let mut board = Board::new(5, 3);
        add_baba_is_you(&mut board, &table, 0);
        board.add(0, 2, baba);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(!result.board.get(0, 2).unwrap().contains(baba));
        assert!(result.board.get(1, 2).unwrap().contains(baba));
    }

    #[test]
    fn wait_does_not_move_you_object() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();

        let mut board = Board::new(5, 3);
        add_baba_is_you(&mut board, &table, 0);
        board.add(3, 2, baba);

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(3, 2).unwrap().contains(baba));
    }

    #[test]
    fn moving_you_onto_win_wins_after_move() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();

        let mut board = Board::new(5, 4);
        add_baba_is_you(&mut board, &table, 0);
        add_flag_is_win(&mut board, &table, 1);
        board.add(0, 3, baba);
        board.add(1, 3, flag);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Won);
        assert_eq!(result.win_phase, Some(SettlementPhase::AfterMove));
    }

    #[test]
    fn text_objects_are_push_due_to_inherent_rule() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let text_flag = table.id_of("text_Flag").unwrap();

        let mut board = Board::new(5, 3);
        add_baba_is_you(&mut board, &table, 0);
        board.add(0, 2, baba);
        board.add(1, 2, text_flag);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(1, 2).unwrap().contains(baba));
        assert!(result.board.get(2, 2).unwrap().contains(text_flag));
    }

    #[test]
    fn infinite_rule_loop_returns_infinite_loop_status() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | ttRock | tIs | tWord | .. |,
            | tRock | tIs | tNot | tWord |,
        };

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::InfiniteLoop);
        assert_eq!(result.board, board);
    }

    #[test]
    fn adjacent_controlled_push_texts_move_only_once_toward_each_other() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            |..|,
            |.|.|tIs|..|,
            |.|ttIs|tIs|tYou|..|,
            |..|,
            |.|tIs|..|,
            |.|tIs|..|,
            |..|,
            |..|tIs|tIs|.|.|,
            ..,
            |tFlag|tIs|tWin|.|Flag|..|,
        };
        let text_is = table.id_of("text_Is").unwrap();

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(!result.board.get(1, 7).unwrap().contains(text_is));
        assert!(result.board.get(2, 7).unwrap().contains(text_is));
        assert!(result.board.get(3, 7).unwrap().contains(text_is));
        assert!(!result.board.get(4, 7).unwrap().contains(text_is));
    }

    #[test]
    fn pushed_text_at_board_edge_blocks_you_movement() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let text_flag = table.id_of("text_Flag").unwrap();

        let mut board = Board::new(4, 3);
        add_baba_is_you(&mut board, &table, 0);
        board.add(2, 2, baba);
        board.add(3, 2, text_flag);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(2, 2).unwrap().contains(baba));
        assert!(result.board.get(3, 2).unwrap().contains(text_flag));
    }

    #[test]
    fn stop_object_blocks_you_movement() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let wall = table.id_of("Wall").unwrap();

        let mut board = Board::new(5, 4);
        add_baba_is_you(&mut board, &table, 0);
        add_wall_is_stop(&mut board, &table, 1);
        board.add(1, 3, baba);
        board.add(2, 3, wall);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(1, 3).unwrap().contains(baba));
        assert!(result.board.get(2, 3).unwrap().contains(wall));
    }

    #[test]
    fn stop_object_blocks_pushed_text_chain() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let wall = table.id_of("Wall").unwrap();
        let text_flag = table.id_of("text_Flag").unwrap();

        let mut board = Board::new(6, 4);
        add_baba_is_you(&mut board, &table, 0);
        add_wall_is_stop(&mut board, &table, 1);
        board.add(1, 3, baba);
        board.add(2, 3, text_flag);
        board.add(3, 3, wall);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(1, 3).unwrap().contains(baba));
        assert!(result.board.get(2, 3).unwrap().contains(text_flag));
        assert!(result.board.get(3, 3).unwrap().contains(wall));
    }

    #[test]
    fn shift_moves_other_objects_in_its_direction() {
        let mut table = default_object_table();
        let belt = table.insert_object_family("Belt");
        table.insert_text_word("Shift");
        let baba = table.id_of("Baba").unwrap();

        let mut board = Board::new(5, 4);
        add_baba_is_you(&mut board, &table, 0);
        add_belt_is_shift(&mut board, &table, 1);
        board.add(1, 3, baba);
        board.add(1, 3, belt);

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(2, 3).unwrap().contains(baba));
        assert!(result.board.get(1, 3).unwrap().contains(belt));
    }

    #[test]
    fn move_objects_move_once_in_their_direction_after_you() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let mut board = Board::new(6, 4);
        add_baba_is_you(&mut board, &table, 0);
        add_baba_is_move(&mut board, &table, 1);
        board.add(1, 3, baba);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(!result.board.get(1, 3).unwrap().contains(baba));
        assert!(!result.board.get(2, 3).unwrap().contains(baba));
        assert!(result.board.get(3, 3).unwrap().contains(baba));
    }

    #[test]
    fn blocked_move_object_turns_around_and_moves_immediately() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let wall = table.id_of("Wall").unwrap();
        let mut board = Board::new(5, 4);
        add_baba_is_you(&mut board, &table, 0);
        add_baba_is_move(&mut board, &table, 1);
        add_wall_is_stop(&mut board, &table, 2);
        board.add(1, 3, baba);
        board.add(2, 3, wall);

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::Continue);
        let baba_object = result
            .board
            .get(0, 3)
            .unwrap()
            .objects
            .iter()
            .find(|object| object.id == baba)
            .copied()
            .unwrap();
        assert_eq!(baba_object.direction, Direction::Left);
        assert!(!result.board.get(1, 3).unwrap().contains(baba));
    }

    #[test]
    fn shift_active_texts_can_converge_despite_text_push() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tBelt | tIs | tShift | .. |,
            | >Belt+tOpen | . | <Belt+tShut | .. |,
        };
        let text_open = table.id_of("text_Open").unwrap();
        let text_shut = table.id_of("text_Shut").unwrap();

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(!result.board.get(0, 1).unwrap().contains(text_open));
        assert!(!result.board.get(2, 1).unwrap().contains(text_shut));
        assert!(result.board.get(1, 1).unwrap().contains(text_open));
        assert!(result.board.get(1, 1).unwrap().contains(text_shut));
    }

    #[test]
    fn shift_uses_start_of_phase_move_list() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tBelt | tIs | tShift | .. |,
            | >Belt+Box | >Belt | . | .. |,
        };
        let box_id = table.id_of("Box").unwrap();

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(result.board.get(1, 1).unwrap().contains(box_id));
        assert!(!result.board.get(2, 1).unwrap().contains(box_id));
    }

    #[test]
    fn select_moves_only_onto_path_or_level_entries() {
        let mut table = default_object_table();
        let cursor = table.id_of("Cursor").unwrap();
        let line = table.id_of("Line").unwrap();
        let board = crate::draw! {
            &mut table;
            | Cursor | Line | . |,
        };

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(!result.board.get(0, 0).unwrap().contains(cursor));
        assert!(result.board.get(1, 0).unwrap().contains(cursor));
        assert!(result.board.get(1, 0).unwrap().contains(line));

        let result = step(&result.board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(1, 0).unwrap().contains(cursor));
        assert!(!result.board.get(2, 0).unwrap().contains(cursor));
    }

    #[test]
    fn select_can_move_onto_runtime_level_entry_without_path() {
        let mut table = default_object_table();
        let level1 = table.insert_object_family("level1");
        let cursor = table.id_of("Cursor").unwrap();
        let mut board = Board::new(2, 1);
        board.add(0, 0, cursor);
        board.add_object(1, 0, BoardObject::level_entry(level1, Direction::Right, 0));

        let result = step_with_level_entries(&board, &mut table, ControlInput::Right, &[]);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(!result.board.get(0, 0).unwrap().contains(cursor));
        assert!(result.board.get(1, 0).unwrap().contains(cursor));
        assert!(result.board.get(1, 0).unwrap().contains(level1));
    }

    #[test]
    fn select_movement_ignores_push_and_stop_collisions() {
        let mut table = default_object_table();
        let cursor = table.id_of("Cursor").unwrap();
        let box_id = table.id_of("Box").unwrap();
        let board = crate::draw! {
            &mut table;
            | tBox | tIs | tPush | . |,
            | tLine | tIs | tStop | . |,
            | Cursor | Line+Box | . | . |,
        };

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(1, 2).unwrap().contains(cursor));
        assert!(result.board.get(1, 2).unwrap().contains(box_id));
        assert!(!result.board.get(2, 2).unwrap().contains(box_id));
    }

    #[test]
    fn moving_you_onto_swap_swaps_positions() {
        let mut table = default_object_table();
        let rock = table.insert_object_family("Rock");
        let baba = table.id_of("Baba").unwrap();

        let mut board = Board::new(5, 4);
        add_baba_is_you(&mut board, &table, 0);
        add_rock_is_swap(&mut board, &table, 1);
        board.add(1, 3, baba);
        board.add(2, 3, rock);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(2, 3).unwrap().contains(baba));
        assert!(result.board.get(1, 3).unwrap().contains(rock));
    }

    #[test]
    fn swap_object_ignores_stop_when_it_moves() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let wall = table.id_of("Wall").unwrap();

        let mut board = Board::new(5, 5);
        add_baba_is_you(&mut board, &table, 0);
        board.add(0, 1, table.id_of("text_Baba").unwrap());
        board.add(1, 1, table.id_of("text_Is").unwrap());
        board.add(2, 1, table.id_of("text_Swap").unwrap());
        add_wall_is_stop(&mut board, &table, 2);
        board.add(1, 4, baba);
        board.add(2, 4, wall);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(2, 4).unwrap().contains(baba));
        assert!(result.board.get(1, 4).unwrap().contains(wall));
    }

    #[test]
    fn swap_text_is_not_pushed_by_inherent_text_push() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let text_flag = table.id_of("text_Flag").unwrap();

        let mut board = Board::new(5, 4);
        add_baba_is_you(&mut board, &table, 0);
        board.add(0, 1, table.id_of("text_Text").unwrap());
        board.add(1, 1, table.id_of("text_Is").unwrap());
        board.add(2, 1, table.id_of("text_Swap").unwrap());
        board.add(1, 3, baba);
        board.add(2, 3, text_flag);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(2, 3).unwrap().contains(baba));
        assert!(result.board.get(1, 3).unwrap().contains(text_flag));
        assert!(!result.board.get(3, 3).unwrap().contains(text_flag));
    }

    #[test]
    fn noun_is_noun_transforms_objects_after_movement() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tBaba | tIs | tYou | .. |,
            | tBaba | tIs | tFlag | .. |,
            | Baba | .. |,
        };
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(!result.board.get(0, 2).unwrap().contains(baba));
        assert!(result.board.get(0, 2).unwrap().contains(flag));
    }

    #[test]
    fn noun_is_text_transforms_object_into_its_text_object() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tBaba | tIs | tYou | .. |,
            | tBaba | tIs | tText | .. |,
            | Baba | .. |,
        };
        let baba = table.id_of("Baba").unwrap();
        let text_baba = table.id_of("text_Baba").unwrap();

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(!result.board.get(0, 2).unwrap().contains(baba));
        assert!(result.board.get(0, 2).unwrap().contains(text_baba));
    }

    #[test]
    fn text_is_noun_transforms_text_objects() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tText | tIs | tBaba | .. |,
            | . | tFlag | .. |,
        };
        let baba = table.id_of("Baba").unwrap();
        let text_flag = table.id_of("text_Flag").unwrap();

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(!result.board.get(1, 1).unwrap().contains(text_flag));
        assert!(result.board.get(1, 1).unwrap().contains(baba));
    }

    #[test]
    fn noun_is_itself_blocks_other_noun_transformations() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tBaba | tIs | tYou | .. |,
            | tBaba | tIs | tBaba | .. |,
            | tBaba | tIs | tFlag | .. |,
            | Baba | .. |,
        };
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(0, 3).unwrap().contains(baba));
        assert!(!result.board.get(0, 3).unwrap().contains(flag));
    }

    #[test]
    fn has_spawns_objects_when_source_is_destroyed() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();
        let water = table.insert_object_family("Water");

        let mut board = Board::new(5, 5);
        add_baba_is_you(&mut board, &table, 0);
        add_baba_has_flag(&mut board, &table, 1);
        add_water_is_sink(&mut board, &table, 2);
        board.add(0, 4, baba);
        board.add(1, 4, water);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(result.board.get(1, 4).unwrap().contains(flag));
        assert!(!result.board.get(1, 4).unwrap().contains(baba));
        assert!(!result.board.get(1, 4).unwrap().contains(water));
    }

    #[test]
    fn duplicate_has_rules_spawn_multiple_objects() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();
        let water = table.insert_object_family("Water");

        let mut board = Board::new(5, 6);
        add_baba_is_you(&mut board, &table, 0);
        add_baba_has_flag(&mut board, &table, 1);
        add_baba_has_flag(&mut board, &table, 2);
        add_water_is_sink(&mut board, &table, 3);
        board.add(0, 5, baba);
        board.add(1, 5, water);

        let result = step(&board, &mut table, ControlInput::Right);
        let flags = result
            .board
            .get(1, 5)
            .unwrap()
            .objects
            .iter()
            .filter(|object| object.id == flag)
            .count();

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert_eq!(flags, 2);
    }

    #[test]
    fn has_text_spawns_corresponding_text_object() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tBaba | tIs | tYou | .. |,
            | tBaba | tHas | tText | .. |,
            | tWater | tIs | tSink | .. |,
            | Baba | Water | .. |,
        };
        let text_baba = table.id_of("text_Baba").unwrap();

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(result.board.get(1, 3).unwrap().contains(text_baba));
    }

    #[test]
    fn make_spawns_object_on_source_tile() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();

        let mut board = Board::new(5, 3);
        add_baba_is_you(&mut board, &table, 0);
        add_baba_make_flag(&mut board, &table, 1);
        board.add(4, 2, baba);

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(4, 2).unwrap().contains(baba));
        assert!(result.board.get(4, 2).unwrap().contains(flag));
    }

    #[test]
    fn make_does_not_duplicate_existing_target_on_same_tile() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();

        let mut board = Board::new(5, 3);
        add_baba_is_you(&mut board, &table, 0);
        add_baba_make_flag(&mut board, &table, 1);
        board.add(4, 2, baba);
        board.add(4, 2, flag);

        let result = step(&board, &mut table, ControlInput::Wait);
        let flags = result
            .board
            .get(4, 2)
            .unwrap()
            .objects
            .iter()
            .filter(|object| object.id == flag)
            .count();

        assert_eq!(result.status, TurnStatus::Continue);
        assert_eq!(flags, 1);
    }

    #[test]
    fn make_text_spawns_corresponding_text_object() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tBaba | tIs | tYou | .. |,
            | tBaba | tMake | tText | .. |,
            | Baba | .. |,
        };
        let text_baba = table.id_of("text_Baba").unwrap();

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(0, 2).unwrap().contains(text_baba));
    }

    #[test]
    fn empty_is_object_fills_empty_cells_after_movement() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tEmpty | tIs | tFlag | .. |,
            | Baba | . |,
        };
        let flag = table.id_of("Flag").unwrap();

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(result.board.get(1, 1).unwrap().contains(flag));
        assert!(!result.board.get(0, 1).unwrap().contains(flag));
    }

    #[test]
    fn object_is_empty_removes_object() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tBaba | tIs | tEmpty | .. |,
            | Baba | . |,
        };
        let baba = table.id_of("Baba").unwrap();

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(!result.board.get(0, 1).unwrap().contains(baba));
    }

    #[test]
    fn facing_wall_is_empty_removes_facing_object() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tBaba | tIs | tYou | .. |,
            | tBaba | tFacing | tWall | tIs | tEmpty | .. |,
            | >Baba | Wall | .. |,
        };
        let baba = table.id_of("Baba").unwrap();

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(!result.board.get(0, 2).unwrap().contains(baba));
    }

    #[test]
    fn facing_wall_is_empty_ignores_object_facing_elsewhere() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tBaba | tIs | tYou | .. |,
            | tBaba | tFacing | tWall | tIs | tEmpty | .. |,
            | ^Baba | Wall | .. |,
        };
        let baba = table.id_of("Baba").unwrap();

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(0, 2).unwrap().contains(baba));
    }

    #[test]
    fn empty_is_stop_blocks_movement_into_empty_cells() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tBaba | tIs | tYou | .. |,
            | tEmpty | tIs | tStop | .. |,
            | Baba | . |,
        };
        let baba = table.id_of("Baba").unwrap();

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(0, 2).unwrap().contains(baba));
        assert!(!result.board.get(1, 2).unwrap().contains(baba));
    }

    #[test]
    fn empty_you_and_empty_win_can_win_on_wait() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | tEmpty | tIs | tYou | .. |,
            | tEmpty | tIs | tWin | .. |,
            | . | . |,
        };

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::Won);
    }

    #[test]
    fn moving_open_into_shut_removes_both_before_stop() {
        let mut table = default_object_table();
        let door = table.insert_object_family("Door");
        let baba = table.id_of("Baba").unwrap();

        let mut board = Board::new(5, 5);
        add_baba_is_you(&mut board, &table, 0);
        add_baba_is_open(&mut board, &table, 1);
        add_door_is_shut(&mut board, &table, 2);
        board.add(0, 3, table.id_of("text_Door").unwrap());
        board.add(1, 3, table.id_of("text_Is").unwrap());
        board.add(2, 3, table.id_of("text_Stop").unwrap());
        board.add(1, 4, baba);
        board.add(2, 4, door);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(!result.board.get(1, 4).unwrap().contains(baba));
        assert!(!result.board.get(2, 4).unwrap().contains(door));
    }

    #[test]
    fn overlapping_open_and_shut_are_removed_after_shift() {
        let mut table = default_object_table();
        let key = table.insert_object_family("Key");
        let door = table.insert_object_family("Door");
        let board = crate::draw! {
            &mut table;
            | tBelt | tIs | tShift | .. |,
            | tKey | tIs | tOpen | .. |,
            | tDoor | tIs | tShut | .. |,
            | >Belt+Key | . | <Belt+Door | .. |,
        };

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(result.board.get(1, 3).unwrap().objects.is_empty());
        assert!(!result.board.cells.iter().any(|cell| cell.contains(key)));
        assert!(!result.board.cells.iter().any(|cell| cell.contains(door)));
    }

    #[test]
    fn sink_clears_itself_and_overlapping_objects() {
        let mut table = default_object_table();
        let water = table.insert_object_family("Water");
        table.insert_text_word("Sink");
        let baba = table.id_of("Baba").unwrap();

        let mut board = Board::new(5, 4);
        add_baba_is_you(&mut board, &table, 0);
        add_water_is_sink(&mut board, &table, 1);
        board.add(1, 3, baba);
        board.add(2, 3, water);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(result.board.get(2, 3).unwrap().objects.is_empty());
    }

    #[test]
    fn defeat_removes_you_and_leaves_defeat_object() {
        let mut table = default_object_table();
        let skull = table.insert_object_family("Skull");
        table.insert_text_word("Defeat");
        let baba = table.id_of("Baba").unwrap();

        let mut board = Board::new(5, 4);
        add_baba_is_you(&mut board, &table, 0);
        add_skull_is_defeat(&mut board, &table, 1);
        board.add(1, 3, baba);
        board.add(2, 3, skull);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert!(!result.board.get(2, 3).unwrap().contains(baba));
        assert!(result.board.get(2, 3).unwrap().contains(skull));
    }

    #[test]
    fn sink_resolves_before_win_after_movement() {
        let mut table = default_object_table();
        let water = table.insert_object_family("Water");
        table.insert_text_word("Sink");
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();

        let mut board = Board::new(5, 5);
        add_baba_is_you(&mut board, &table, 0);
        add_flag_is_win(&mut board, &table, 1);
        add_water_is_sink(&mut board, &table, 2);
        board.add(0, 4, baba);
        board.add(1, 4, flag);
        board.add(1, 4, water);

        let result = step(&board, &mut table, ControlInput::Right);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert_eq!(result.win_phase, None);
        assert!(result.board.get(1, 4).unwrap().objects.is_empty());
    }

    #[test]
    fn existing_you_win_overlap_does_not_win_before_movement() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();

        let mut board = Board::new(5, 4);
        add_baba_is_you(&mut board, &table, 0);
        add_flag_is_win(&mut board, &table, 1);
        board.add(3, 3, baba);
        board.add(3, 3, flag);

        let result = step(&board, &mut table, ControlInput::Left);

        assert_eq!(result.status, TurnStatus::Continue);
        assert_eq!(result.win_phase, None);
        assert!(result.board.get(2, 3).unwrap().contains(baba));
        assert!(result.board.get(3, 3).unwrap().contains(flag));
    }

    #[test]
    fn existing_you_win_overlap_wins_after_wait() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();

        let mut board = Board::new(5, 4);
        add_baba_is_you(&mut board, &table, 0);
        add_flag_is_win(&mut board, &table, 1);
        board.add(3, 3, baba);
        board.add(3, 3, flag);

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::Won);
        assert_eq!(result.win_phase, Some(SettlementPhase::AfterMove));
        assert!(result.board.get(3, 3).unwrap().contains(baba));
        assert!(result.board.get(3, 3).unwrap().contains(flag));
    }

    #[test]
    fn float_you_does_not_win_on_non_float_win() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();

        let mut board = Board::new(5, 5);
        add_baba_is_you(&mut board, &table, 0);
        add_baba_is_float(&mut board, &table, 1);
        add_flag_is_win(&mut board, &table, 2);
        board.add(3, 4, baba);
        board.add(3, 4, flag);

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::Continue);
        assert_eq!(result.win_phase, None);
        assert!(result.board.get(3, 4).unwrap().contains(baba));
        assert!(result.board.get(3, 4).unwrap().contains(flag));
    }

    #[test]
    fn float_you_wins_on_float_win() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let flag = table.id_of("Flag").unwrap();

        let mut board = Board::new(5, 6);
        add_baba_is_you(&mut board, &table, 0);
        add_baba_is_float(&mut board, &table, 1);
        add_flag_is_win(&mut board, &table, 2);
        add_flag_is_float(&mut board, &table, 3);
        board.add(3, 5, baba);
        board.add(3, 5, flag);

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::Won);
        assert_eq!(result.win_phase, Some(SettlementPhase::AfterMove));
    }

    #[test]
    fn float_you_ignores_non_float_defeat() {
        let mut table = default_object_table();
        let skull = table.insert_object_family("Skull");
        let baba = table.id_of("Baba").unwrap();

        let mut board = Board::new(5, 5);
        add_baba_is_you(&mut board, &table, 0);
        add_baba_is_float(&mut board, &table, 1);
        add_skull_is_defeat(&mut board, &table, 2);
        board.add(3, 4, baba);
        board.add(3, 4, skull);

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(3, 4).unwrap().contains(baba));
        assert!(result.board.get(3, 4).unwrap().contains(skull));
    }

    #[test]
    fn float_you_does_not_sink_with_non_float_sink() {
        let mut table = default_object_table();
        let water = table.insert_object_family("Water");
        let baba = table.id_of("Baba").unwrap();

        let mut board = Board::new(5, 5);
        add_baba_is_you(&mut board, &table, 0);
        add_baba_is_float(&mut board, &table, 1);
        add_water_is_sink(&mut board, &table, 2);
        board.add(3, 4, baba);
        board.add(3, 4, water);

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(3, 4).unwrap().contains(baba));
        assert!(result.board.get(3, 4).unwrap().contains(water));
    }

    #[test]
    fn float_shift_only_moves_same_float_objects() {
        let mut table = default_object_table();
        let belt = table.insert_object_family("Belt");
        let baba = table.id_of("Baba").unwrap();

        let mut board = Board::new(5, 5);
        add_baba_is_you(&mut board, &table, 0);
        add_belt_is_shift(&mut board, &table, 1);
        board.add(0, 2, table.id_of("text_Belt").unwrap());
        board.add(1, 2, table.id_of("text_Is").unwrap());
        board.add(2, 2, table.id_of("text_Float").unwrap());
        board.add_object(1, 4, BoardObject::new(baba));
        board.add_object(1, 4, BoardObject::with_direction(belt, Direction::Right));

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::Continue);
        assert!(result.board.get(1, 4).unwrap().contains(baba));
        assert!(!result.board.get(2, 4).unwrap().contains(baba));
    }

    #[test]
    fn tele_branches_to_all_same_type_destinations() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let box_id = table.id_of("Box").unwrap();

        let mut board = Board::new(6, 4);
        add_baba_is_you(&mut board, &table, 0);
        add_box_is_tele(&mut board, &table, 1);
        board.add(0, 3, baba);
        board.add(0, 3, box_id);
        board.add(2, 3, box_id);
        board.add(4, 3, box_id);

        let results = step_branches_with_level_entries(&board, &mut table, ControlInput::Wait, &[]);

        assert_eq!(results.len(), 2);
        assert!(
            results
                .iter()
                .any(|result| result.board.get(2, 3).unwrap().contains(baba))
        );
        assert!(
            results
                .iter()
                .any(|result| result.board.get(4, 3).unwrap().contains(baba))
        );
    }

    #[test]
    fn tele_requires_passenger_and_source_to_share_float_layer() {
        let mut table = default_object_table();
        let baba = table.id_of("Baba").unwrap();
        let box_id = table.id_of("Box").unwrap();

        let mut board = Board::new(6, 5);
        add_baba_is_you(&mut board, &table, 0);
        add_baba_is_float(&mut board, &table, 1);
        add_box_is_tele(&mut board, &table, 2);
        board.add(0, 4, baba);
        board.add(0, 4, box_id);
        board.add(2, 4, box_id);

        let results = step_branches_with_level_entries(&board, &mut table, ControlInput::Wait, &[]);

        assert_eq!(results.len(), 1);
        assert!(results[0].board.get(0, 4).unwrap().contains(baba));
        assert!(!results[0].board.get(2, 4).unwrap().contains(baba));
    }

    #[test]
    fn no_you_after_settlement_loses() {
        let mut table = default_object_table();
        let flag = table.id_of("Flag").unwrap();

        let mut board = Board::new(5, 3);
        add_flag_is_win(&mut board, &table, 0);
        board.add(3, 2, flag);

        let result = step(&board, &mut table, ControlInput::Wait);

        assert_eq!(result.status, TurnStatus::LostNoYou);
        assert_eq!(result.win_phase, None);
    }
}
