use crate::board::{Board, BoardObject};
use crate::level_manager::LevelManager;
use crate::object::{ObjectId, ObjectTable};

/// Build the initial level-entry icon table from level names.
///
/// Each level gets a vec of ObjectIds representing the icon objects that
/// should appear on the map for that level's entry point.
pub fn level_entry_icons(manager: &LevelManager, table: &ObjectTable) -> Vec<Vec<ObjectId>> {
    manager
        .level_names()
        .map(|name| table.id_of(name).into_iter().collect())
        .collect()
}

/// Prepare a board for a given level index by cloning the stored board and
/// applying the current level-entry icon overrides.
pub fn fresh_board_for_level(
    manager: &LevelManager,
    table: &ObjectTable,
    level_entry_icons: &[Vec<ObjectId>],
    index: usize,
) -> Option<Board> {
    let mut board = manager.board_at(index)?.clone();
    apply_level_entry_icons(&mut board, table, manager, level_entry_icons);
    Some(board)
}

/// Replace level-name objects on a board with their current icon overrides.
pub fn apply_level_entry_icons(
    board: &mut Board,
    table: &ObjectTable,
    manager: &LevelManager,
    level_entry_icons: &[Vec<ObjectId>],
) {
    for index in 0..manager.level_count() {
        let Some(name) = manager.name_at(index) else {
            continue;
        };
        let Some(icons) = level_entry_icons.get(index) else {
            continue;
        };

        replace_level_icon(board, table, index, name, icons);
    }
}

/// Replace a single level-name object on a board with the given icon objects.
///
/// Returns `true` if a replacement was made.
pub fn replace_level_icon(
    board: &mut Board,
    table: &ObjectTable,
    level_index: usize,
    level_name: &str,
    new_icons: &[ObjectId],
) -> bool {
    let Some(level_name_id) = table.id_of(level_name) else {
        return false;
    };

    for cell in &mut board.cells {
        let Some(pos) = cell
            .objects
            .iter()
            .position(|object| object.id == level_name_id)
        else {
            continue;
        };

        let source = cell.objects.remove(pos);

        for (icon_index, &id) in new_icons.iter().enumerate() {
            let object = if icon_index == 0 {
                let mut object = source.with_id(id);
                object.level_entry = Some(level_index);
                object
            } else {
                BoardObject::level_entry(id, source.direction, level_index)
            };
            cell.objects.push(object);
        }

        cell.objects.sort_unstable();
        return true;
    }

    false
}
