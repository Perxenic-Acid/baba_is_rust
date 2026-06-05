use crate::object::ObjectId;
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

static NEXT_BOARD_OBJECT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

fn next_instance_id() -> u64 {
    NEXT_BOARD_OBJECT_INSTANCE_ID.fetch_add(1, AtomicOrdering::Relaxed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    pub fn delta(self) -> (isize, isize) {
        match self {
            Self::Up => (0, -1),
            Self::Down => (0, 1),
            Self::Left => (-1, 0),
            Self::Right => (1, 0),
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Self::Up => Self::Down,
            Self::Down => Self::Up,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BoardObject {
    pub id: ObjectId,
    pub direction: Direction,
    pub level_entry: Option<usize>,
    pub instance_id: u64,
}

impl BoardObject {
    pub fn new(id: ObjectId) -> Self {
        Self::with_direction(id, Direction::Right)
    }

    pub fn with_direction(id: ObjectId, direction: Direction) -> Self {
        Self {
            id,
            direction,
            level_entry: None,
            instance_id: next_instance_id(),
        }
    }

    pub fn level_entry(id: ObjectId, direction: Direction, level_index: usize) -> Self {
        Self {
            id,
            direction,
            level_entry: Some(level_index),
            instance_id: next_instance_id(),
        }
    }

    pub fn with_id(self, id: ObjectId) -> Self {
        Self { id, ..self }
    }

    pub fn spawned_like(id: ObjectId, direction: Direction, level_entry: Option<usize>) -> Self {
        Self {
            id,
            direction,
            level_entry,
            instance_id: next_instance_id(),
        }
    }

    pub fn same_instance(self, other: Self) -> bool {
        self.instance_id == other.instance_id
    }

    fn semantic_key(self) -> (ObjectId, Direction, Option<usize>) {
        (self.id, self.direction, self.level_entry)
    }
}

impl PartialEq for BoardObject {
    fn eq(&self, other: &Self) -> bool {
        self.semantic_key() == other.semantic_key()
    }
}

impl Eq for BoardObject {}

impl Hash for BoardObject {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.semantic_key().hash(state);
    }
}

impl PartialOrd for BoardObject {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for BoardObject {
    fn cmp(&self, other: &Self) -> Ordering {
        self.semantic_key().cmp(&other.semantic_key())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Cell {
    pub objects: Vec<BoardObject>,
}

impl Cell {
    pub fn contains(&self, id: ObjectId) -> bool {
        self.objects.iter().any(|object| object.id == id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Board {
    pub width: usize,
    pub height: usize,
    pub cells: Vec<Cell>,
}

impl Board {
    pub fn new(width: usize, height: usize) -> Self {
        let len = width.saturating_mul(height);

        Self {
            width,
            height,
            cells: vec![Cell::default(); len],
        }
    }

    pub fn index(&self, x: usize, y: usize) -> Option<usize> {
        if x < self.width && y < self.height {
            Some(y * self.width + x)
        } else {
            None
        }
    }

    pub fn get(&self, x: usize, y: usize) -> Option<&Cell> {
        let idx = self.index(x, y)?;
        Some(&self.cells[idx])
    }

    pub fn get_mut(&mut self, x: usize, y: usize) -> Option<&mut Cell> {
        let idx = self.index(x, y)?;
        Some(&mut self.cells[idx])
    }

    pub fn add(&mut self, x: usize, y: usize, object: ObjectId) -> bool {
        self.add_object(x, y, BoardObject::new(object))
    }

    pub fn add_with_direction(
        &mut self,
        x: usize,
        y: usize,
        object: ObjectId,
        direction: Direction,
    ) -> bool {
        self.add_object(x, y, BoardObject::with_direction(object, direction))
    }

    pub fn add_object(&mut self, x: usize, y: usize, object: BoardObject) -> bool {
        let Some(cell) = self.get_mut(x, y) else {
            return false;
        };

        cell.objects.push(object);
        true
    }

    pub fn remove_one(&mut self, x: usize, y: usize, object: ObjectId) -> bool {
        self.take_one(x, y, object).is_some()
    }

    pub fn take_one(&mut self, x: usize, y: usize, object: ObjectId) -> Option<BoardObject> {
        let Some(cell) = self.get_mut(x, y) else {
            return None;
        };

        let Some(pos) = cell.objects.iter().position(|placed| placed.id == object) else {
            return None;
        };

        Some(cell.objects.remove(pos))
    }

    pub fn take_object(&mut self, x: usize, y: usize, object: BoardObject) -> Option<BoardObject> {
        let Some(cell) = self.get_mut(x, y) else {
            return None;
        };

        let pos = cell
            .objects
            .iter()
            .position(|placed| placed.same_instance(object))
            .or_else(|| cell.objects.iter().position(|placed| *placed == object))?;

        Some(cell.objects.remove(pos))
    }

    pub fn canonicalize(&mut self) {
        for cell in &mut self.cells {
            cell.objects.sort_unstable();
        }
    }
}

impl Default for Board {
    fn default() -> Self {
        Self::new(8, 8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_object_semantic_equality_ignores_instance_id() {
        let id = ObjectId(7);
        let first = BoardObject::new(id);
        let second = BoardObject::new(id);

        assert_eq!(first, second);
        assert!(!first.same_instance(second));
    }

    #[test]
    fn take_object_prefers_exact_instance() {
        let id = ObjectId(7);
        let first = BoardObject::new(id);
        let second = BoardObject::new(id);
        let mut board = Board::new(1, 1);
        board.add_object(0, 0, first);
        board.add_object(0, 0, second);

        let removed = board.take_object(0, 0, second).unwrap();

        assert!(removed.same_instance(second));
        assert!(board.get(0, 0).unwrap().objects[0].same_instance(first));
    }

    // --- Direction tests ---

    #[test]
    fn direction_delta_up() {
        assert_eq!(Direction::Up.delta(), (0, -1));
    }

    #[test]
    fn direction_delta_down() {
        assert_eq!(Direction::Down.delta(), (0, 1));
    }

    #[test]
    fn direction_delta_left() {
        assert_eq!(Direction::Left.delta(), (-1, 0));
    }

    #[test]
    fn direction_delta_right() {
        assert_eq!(Direction::Right.delta(), (1, 0));
    }

    #[test]
    fn direction_opposite_is_symmetric() {
        assert_eq!(Direction::Up.opposite(), Direction::Down);
        assert_eq!(Direction::Down.opposite(), Direction::Up);
        assert_eq!(Direction::Left.opposite(), Direction::Right);
        assert_eq!(Direction::Right.opposite(), Direction::Left);
    }

    // --- BoardObject tests ---

    #[test]
    fn board_object_new_defaults_to_right() {
        let obj = BoardObject::new(ObjectId(0));
        assert_eq!(obj.direction, Direction::Right);
        assert!(obj.level_entry.is_none());
    }

    #[test]
    fn board_object_with_direction() {
        let obj = BoardObject::with_direction(ObjectId(1), Direction::Up);
        assert_eq!(obj.id, ObjectId(1));
        assert_eq!(obj.direction, Direction::Up);
    }

    #[test]
    fn board_object_level_entry_stores_index() {
        let obj = BoardObject::level_entry(ObjectId(2), Direction::Left, 42);
        assert_eq!(obj.level_entry, Some(42));
        assert_eq!(obj.direction, Direction::Left);
    }

    #[test]
    fn board_object_with_id_preserves_other_fields() {
        let original = BoardObject::with_direction(ObjectId(0), Direction::Up);
        let replaced = original.with_id(ObjectId(5));
        assert_eq!(replaced.id, ObjectId(5));
        assert_eq!(replaced.direction, Direction::Up);
        assert_eq!(replaced.instance_id, original.instance_id);
    }

    #[test]
    fn board_object_spawned_like_gets_new_instance_id() {
        let first = BoardObject::new(ObjectId(0));
        let spawned = BoardObject::spawned_like(ObjectId(0), Direction::Right, None);
        assert!(!first.same_instance(spawned));
    }

    #[test]
    fn board_object_equality_ignores_instance_id_but_checks_semantics() {
        let a = BoardObject::with_direction(ObjectId(0), Direction::Up);
        let b = BoardObject::with_direction(ObjectId(0), Direction::Down);
        assert_ne!(a, b);
    }

    #[test]
    fn board_object_ordering_is_deterministic() {
        let a = BoardObject::new(ObjectId(0));
        let b = BoardObject::new(ObjectId(1));
        assert!(a < b);
    }

    // --- Cell tests ---

    #[test]
    fn cell_contains_finds_object_by_id() {
        let id = ObjectId(3);
        let cell = Cell {
            objects: vec![BoardObject::new(id)],
        };
        assert!(cell.contains(id));
        assert!(!cell.contains(ObjectId(999)));
    }

    // --- Board tests ---

    #[test]
    fn board_new_dimensions() {
        let board = Board::new(5, 3);
        assert_eq!(board.width, 5);
        assert_eq!(board.height, 3);
        assert_eq!(board.cells.len(), 15);
    }

    #[test]
    fn board_default_is_8x8() {
        let board = Board::default();
        assert_eq!(board.width, 8);
        assert_eq!(board.height, 8);
    }

    #[test]
    fn board_index_in_bounds() {
        let board = Board::new(3, 3);
        assert_eq!(board.index(0, 0), Some(0));
        assert_eq!(board.index(2, 2), Some(8));
        assert_eq!(board.index(1, 2), Some(7));
    }

    #[test]
    fn board_index_out_of_bounds() {
        let board = Board::new(3, 3);
        assert_eq!(board.index(3, 0), None);
        assert_eq!(board.index(0, 3), None);
    }

    #[test]
    fn board_get_returns_cell() {
        let board = Board::new(2, 2);
        assert!(board.get(0, 0).is_some());
        assert!(board.get(2, 0).is_none());
    }

    #[test]
    fn board_add_and_get() {
        let mut board = Board::new(3, 3);
        let id = ObjectId(1);
        assert!(board.add(1, 1, id));
        assert!(board.get(1, 1).unwrap().contains(id));
        assert!(!board.get(0, 0).unwrap().contains(id));
    }

    #[test]
    fn board_add_out_of_bounds_returns_false() {
        let mut board = Board::new(2, 2);
        assert!(!board.add(5, 5, ObjectId(0)));
    }

    #[test]
    fn board_add_with_direction() {
        let mut board = Board::new(2, 2);
        let id = ObjectId(4);
        assert!(board.add_with_direction(0, 0, id, Direction::Up));
        let cell = board.get(0, 0).unwrap();
        assert_eq!(cell.objects[0].direction, Direction::Up);
    }

    #[test]
    fn board_remove_one_removes_single_instance() {
        let mut board = Board::new(2, 2);
        let id = ObjectId(1);
        board.add(0, 0, id);
        board.add(0, 0, id);
        assert!(board.remove_one(0, 0, id));
        assert_eq!(board.get(0, 0).unwrap().objects.len(), 1);
    }

    #[test]
    fn board_remove_one_returns_false_when_absent() {
        let mut board = Board::new(2, 2);
        assert!(!board.remove_one(0, 0, ObjectId(99)));
    }

    #[test]
    fn board_take_one_returns_removed_object() {
        let mut board = Board::new(2, 2);
        let id = ObjectId(7);
        board.add(0, 0, id);
        let taken = board.take_one(0, 0, id);
        assert!(taken.is_some());
        assert_eq!(taken.unwrap().id, id);
        assert!(board.get(0, 0).unwrap().objects.is_empty());
    }

    #[test]
    fn board_take_one_out_of_bounds_returns_none() {
        let mut board = Board::new(1, 1);
        assert!(board.take_one(5, 5, ObjectId(0)).is_none());
    }

    #[test]
    fn board_take_object_falls_back_to_semantic_match() {
        let id = ObjectId(7);
        let original = BoardObject::new(id);
        let lookalike = BoardObject::new(id);
        let mut board = Board::new(1, 1);
        board.add_object(0, 0, original);

        let removed = board.take_object(0, 0, lookalike).unwrap();
        assert!(removed.same_instance(original));
    }

    #[test]
    fn board_take_object_out_of_bounds_returns_none() {
        let mut board = Board::new(1, 1);
        assert!(board.take_object(5, 5, BoardObject::new(ObjectId(0))).is_none());
    }

    #[test]
    fn board_canonicalize_sorts_objects_in_cells() {
        let mut board = Board::new(1, 1);
        board.add(0, 0, ObjectId(3));
        board.add(0, 0, ObjectId(1));
        board.add(0, 0, ObjectId(2));
        board.canonicalize();
        let ids: Vec<_> = board.get(0, 0).unwrap().objects.iter().map(|o| o.id).collect();
        assert_eq!(ids, vec![ObjectId(1), ObjectId(2), ObjectId(3)]);
    }

    #[test]
    fn board_zero_size_has_no_cells() {
        let board = Board::new(0, 0);
        assert!(board.cells.is_empty());
        assert_eq!(board.index(0, 0), None);
    }
}
