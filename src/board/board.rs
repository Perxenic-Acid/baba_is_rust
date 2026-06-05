use crate::object::ObjectId;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BoardObject {
    pub id: ObjectId,
    pub direction: Direction,
    pub level_entry: Option<usize>,
}

impl BoardObject {
    pub fn new(id: ObjectId) -> Self {
        Self {
            id,
            direction: Direction::Right,
            level_entry: None,
        }
    }

    pub fn level_entry(id: ObjectId, direction: Direction, level_index: usize) -> Self {
        Self {
            id,
            direction,
            level_entry: Some(level_index),
        }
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
        self.add_object(
            x,
            y,
            BoardObject {
                id: object,
                direction,
                level_entry: None,
            },
        )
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
            .position(|placed| *placed == object)
            .or_else(|| {
                cell.objects
                    .iter()
                    .position(|placed| placed.id == object.id)
            })?;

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
