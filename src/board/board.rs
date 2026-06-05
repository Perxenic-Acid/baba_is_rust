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
}
