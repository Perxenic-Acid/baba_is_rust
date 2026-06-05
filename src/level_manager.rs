use crate::board::Board;
use crate::draw::try_draw_from_str;
use crate::object::ObjectTable;
use std::error::Error;
use std::fs;
use std::path::Path;

#[derive(Debug)]
pub struct LevelManager {
    levels: Vec<(String, Board)>,
    current_index: usize,
}

impl LevelManager {
    /// Create a new LevelManager by loading all .baba files from the given directory.
    /// Files are sorted by name.
    pub fn new(maps_dir: &str, table: &mut ObjectTable) -> Result<Self, Box<dyn Error>> {
        let path = Path::new(maps_dir);

        if !path.exists() {
            return Err(format!("Maps directory not found: {maps_dir}").into());
        }

        if !path.is_dir() {
            return Err(format!("Path is not a directory: {maps_dir}").into());
        }

        let mut levels = Vec::new();

        // Collect all .baba files
        let entries = fs::read_dir(path)?;
        let mut files = Vec::new();
        for entry in entries {
            let entry = entry?;
            if entry
                .path()
                .extension()
                .map(|ext| ext == "baba")
                .unwrap_or(false)
            {
                files.push(entry);
            }
        }

        if files.is_empty() {
            return Err(format!("No .baba files found in {maps_dir}").into());
        }

        // Sort files by name
        files.sort_by_key(|entry| entry.file_name());

        // Load each file
        for entry in files {
            let file_path = entry.path();
            let file_name = entry.file_name();
            let name = file_name
                .to_string_lossy()
                .trim_end_matches(".baba")
                .to_string();

            let path_str = file_path
                .to_str()
                .ok_or_else(|| format!("Non-UTF-8 file path: {}", file_path.display()))?;
            match load_level(table, path_str) {
                Ok(board) => {
                    levels.push((name, board));
                }
                Err(e) => {
                    return Err(format!("Failed to load level {}: {}", name, e).into());
                }
            }
        }

        let current_index = levels
            .iter()
            .position(|(name, _)| name.eq_ignore_ascii_case("map"))
            .unwrap_or(0);

        Ok(Self {
            levels,
            current_index,
        })
    }

    /// Get the current board
    pub fn current_board(&self) -> Option<&Board> {
        self.levels.get(self.current_index).map(|(_, board)| board)
    }

    pub fn board_at(&self, index: usize) -> Option<&Board> {
        self.levels.get(index).map(|(_, board)| board)
    }

    pub fn current_board_mut(&mut self) -> Option<&mut Board> {
        self.levels
            .get_mut(self.current_index)
            .map(|(_, board)| board)
    }

    pub fn board_at_mut(&mut self, index: usize) -> Option<&mut Board> {
        self.levels.get_mut(index).map(|(_, board)| board)
    }

    pub fn replace_current_board(&mut self, board: Board) -> bool {
        let Some((_, current)) = self.levels.get_mut(self.current_index) else {
            return false;
        };

        *current = board;
        true
    }

    /// Get the current level name
    pub fn current_name(&self) -> Option<&str> {
        self.levels
            .get(self.current_index)
            .map(|(name, _)| name.as_str())
    }

    pub fn name_at(&self, index: usize) -> Option<&str> {
        self.levels.get(index).map(|(name, _)| name.as_str())
    }

    pub fn level_index_by_name(&self, name: &str) -> Option<usize> {
        self.levels
            .iter()
            .position(|(level_name, _)| level_name.eq_ignore_ascii_case(name))
    }

    pub fn level_names(&self) -> impl Iterator<Item = &str> {
        self.levels.iter().map(|(name, _)| name.as_str())
    }

    /// Move to the next level. Returns true if successful, false if already at the last level.
    pub fn next_level(&mut self) -> bool {
        if self.current_index + 1 < self.levels.len() {
            self.current_index += 1;
            true
        } else {
            false
        }
    }

    /// Move to the previous level. Returns true if successful, false if already at the first level.
    pub fn prev_level(&mut self) -> bool {
        if self.current_index > 0 {
            self.current_index -= 1;
            true
        } else {
            false
        }
    }

    /// Set the current level to the specified index. Returns true if successful, false if index is out of bounds.
    pub fn set_level(&mut self, index: usize) -> bool {
        if index < self.levels.len() {
            self.current_index = index;
            true
        } else {
            false
        }
    }

    /// Get the total number of levels
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }

    /// Get the current level index
    pub fn current_index(&self) -> usize {
        self.current_index
    }
}

/// Load a level from a .baba file
fn load_level(table: &mut ObjectTable, path: &str) -> Result<Board, Box<dyn Error>> {
    let contents = fs::read_to_string(path)?;

    // Preprocess: add commas to lines that don't have them
    // This handles the case where width/height declarations need commas
    let processed = contents
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                String::new()
            } else if trimmed.ends_with(',') || trimmed.ends_with("|") || trimmed == ".." {
                // Already has a trailing comma or is a row separator
                if trimmed.ends_with("|") && !trimmed.ends_with(",") {
                    format!("{},", trimmed)
                } else {
                    trimmed.to_string()
                }
            } else if trimmed.starts_with("width:") || trimmed.starts_with("height:") {
                // Add comma to directive lines
                format!("{},", trimmed)
            } else {
                trimmed.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");

    Ok(try_draw_from_str(table, &processed)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_level_manager_creation() {
        let mut table = crate::object::default_object_table();
        let manager = LevelManager::new("./maps", &mut table);

        assert!(manager.is_ok());
        let manager = manager.unwrap();
        assert!(manager.level_count() >= 5);
        assert_eq!(manager.current_name(), Some("Map"));
        assert!(manager.level_index_by_name("level1").is_some());
        assert!(manager.level_index_by_name("level1-sublevel1").is_some());
        assert!(manager.level_index_by_name("level2").is_some());
        assert!(manager.level_index_by_name("level3").is_some());
    }

    #[test]
    fn test_level_manager_navigation() {
        let mut table = crate::object::default_object_table();
        let mut manager = LevelManager::new("./maps", &mut table).unwrap();

        assert_eq!(manager.current_name(), Some("Map"));

        let mut visited = 1;
        while manager.next_level() {
            visited += 1;
        }

        assert_eq!(visited, manager.level_count());
        assert!(!manager.next_level());

        while manager.prev_level() {}

        assert_eq!(manager.current_name(), Some("Map"));
        assert!(!manager.prev_level());
    }

    #[test]
    fn test_level_manager_set_level() {
        let mut table = crate::object::default_object_table();
        let mut manager = LevelManager::new("./maps", &mut table).unwrap();

        let level3 = manager.level_index_by_name("level3").unwrap();

        assert!(manager.set_level(level3));
        assert_eq!(manager.current_name(), Some("level3"));
        assert!(!manager.set_level(manager.level_count()));
    }

    #[test]
    fn test_level_manager_current_board() {
        let mut table = crate::object::default_object_table();
        let manager = LevelManager::new("./maps", &mut table).unwrap();

        assert!(manager.current_board().is_some());
        assert!(manager.current_board().unwrap().width > 0);
    }

    #[test]
    fn test_map_contains_cursor_and_level_entries() {
        let mut table = crate::object::default_object_table();
        let manager = LevelManager::new("./maps", &mut table).unwrap();
        let board = manager.current_board().unwrap();

        assert_eq!(manager.current_name(), Some("Map"));
        assert!(
            board
                .cells
                .iter()
                .any(|cell| cell.contains(table.id_of("Cursor").unwrap()))
        );
        assert!(
            board
                .cells
                .iter()
                .any(|cell| cell.contains(table.id_of("level1").unwrap()))
        );
    }
}
