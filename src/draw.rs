use crate::board::{Board, Direction};
use crate::object::{ObjectId, ObjectTable, TEXT_PREFIX};
use std::error::Error;
use std::fmt;
use std::fs;

#[macro_export]
macro_rules! draw {
    ($table:expr; $($layout:tt)*) => {{
        $crate::draw::draw_from_str($table, stringify!($($layout)*))
    }};
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrawError {
    InvalidRow(String),
    InvalidInteger { name: String, value: String, source: std::num::ParseIntError },
    HeightTooSmall { height: usize, fixed_rows: usize },
    RowTooWide { row_width: usize, board_width: usize },
}

impl fmt::Display for DrawError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRow(row) => write!(f, "draw row must be wrapped in |...|: {row}"),
            Self::InvalidInteger { name, value, source } => {
                write!(f, "draw {name} must be a positive integer: {value}: {source}")
            }
            Self::HeightTooSmall { height, fixed_rows } => {
                write!(f, "draw height {height} is smaller than fixed row count {fixed_rows}")
            }
            Self::RowTooWide { row_width, board_width } => {
                write!(f, "draw row width {row_width} exceeds board width {board_width}")
            }
        }
    }
}

impl Error for DrawError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InvalidInteger { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ParsedRow {
    Cells(Vec<CellSpec>),
    Fill,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CellSpec {
    Empty,
    Fill(Vec<ObjectSpec>),
    Objects(Vec<ObjectSpec>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ObjectSpec {
    name: String,
    direction: Direction,
}

pub fn draw_from_file(table: &mut ObjectTable, path: &str) -> Result<Board, Box<dyn Error>> {
    let contents = fs::read_to_string(path)?;
    Ok(try_draw_from_str(table, &contents)?)
}

pub fn try_draw_from_str(table: &mut ObjectTable, source: &str) -> Result<Board, DrawError> {
    let mut width = None;
    let mut height = None;
    let mut rows = Vec::new();

    for item in source.split(',') {
        let item = item.trim();

        if item.is_empty() {
            continue;
        }

        let compact = compact(item);

        if let Some(value) = compact.strip_prefix("width:") {
            width = Some(try_parse_usize(value, "width")?);
            continue;
        }

        if let Some(value) = compact.strip_prefix("height:") {
            height = Some(try_parse_usize(value, "height")?);
            continue;
        }

        if compact == ".." {
            rows.push(ParsedRow::Fill);
            continue;
        }

        rows.push(ParsedRow::Cells(try_parse_row(item)?));
    }

    let width = width.unwrap_or_else(|| infer_width(&rows));
    let expanded_rows = try_expand_rows(rows, width, height)?;
    let mut board = Board::new(width, expanded_rows.len());

    for (y, row) in expanded_rows.iter().enumerate() {
        for (x, objects) in row.iter().enumerate() {
            for object in objects {
                let id = object_id(table, &object.name);
                board.add_with_direction(x, y, id, object.direction);
            }
        }
    }

    Ok(board)
}

pub fn draw_from_str(table: &mut ObjectTable, source: &str) -> Board {
    try_draw_from_str(table, source).expect("draw_from_str failed")
}

fn try_parse_row(item: &str) -> Result<Vec<CellSpec>, DrawError> {
    let trimmed = item.trim();

    if !(trimmed.starts_with('|') && trimmed.ends_with('|')) {
        return Err(DrawError::InvalidRow(item.to_string()));
    }

    Ok(trimmed
        .trim_matches('|')
        .split('|')
        .flat_map(parse_cell)
        .collect())
}

fn parse_cell(cell: &str) -> Vec<CellSpec> {
    let trimmed = cell.trim();

    if let Some(text_rule) = trimmed.strip_prefix("t:") {
        return parse_text_rule_cells(text_rule);
    }

    let cell = compact(trimmed);

    if cell.is_empty() {
        return vec![CellSpec::Empty];
    }

    if let Some(prefix) = cell.strip_suffix("..")
        && !prefix.is_empty()
    {
        return vec![CellSpec::Fill(prefix.split('+').map(object_spec).collect())];
    }

    let (cell, repeat) = split_repeat(&cell);
    let spec = match cell {
        "." => CellSpec::Empty,
        ".." if repeat == 1 => CellSpec::Fill(Vec::new()),
        ".." => CellSpec::Empty,
        _ => CellSpec::Objects(cell.split('+').map(object_spec).collect()),
    };

    vec![spec; repeat]
}

fn parse_text_rule_cells(text_rule: &str) -> Vec<CellSpec> {
    text_rule
        .split_whitespace()
        .map(text_rule_token)
        .map(|token| CellSpec::Objects(vec![object_spec(&token)]))
        .collect()
}

fn text_rule_token(token: &str) -> String {
    if token.chars().next() == Some('t')
        && token
            .chars()
            .nth(1)
            .is_some_and(|ch| ch.is_ascii_uppercase())
    {
        token.to_string()
    } else {
        format!("t{token}")
    }
}

fn split_repeat(cell: &str) -> (&str, usize) {
    let Some((prefix, suffix)) = cell.rsplit_once('*') else {
        return (cell, 1);
    };

    if prefix.is_empty() || suffix.is_empty() || !suffix.chars().all(|ch| ch.is_ascii_digit()) {
        return (cell, 1);
    }

    (prefix, parse_usize(suffix, "repeat"))
}

fn object_spec(token: &str) -> ObjectSpec {
    let (direction, token) = match token.chars().next() {
        Some('^') => (Direction::Up, &token[1..]),
        Some('v') => (Direction::Down, &token[1..]),
        Some('<') => (Direction::Left, &token[1..]),
        Some('>') => (Direction::Right, &token[1..]),
        _ => (Direction::Right, token),
    };

    ObjectSpec {
        name: object_name(token),
        direction,
    }
}

fn object_name(token: &str) -> String {
    let text_depth = token.chars().take_while(|&ch| ch == 't').count();
    let atom = &token[text_depth..];

    if text_depth > 0 && atom.chars().next().is_some_and(char::is_uppercase) {
        let mut name = atom.to_string();

        for _ in 0..text_depth {
            name = format!("{TEXT_PREFIX}{name}");
        }

        return name;
    }

    token.to_string()
}

fn object_id(table: &mut ObjectTable, name: &str) -> ObjectId {
    if let Some(atom) = name.strip_prefix(TEXT_PREFIX) {
        table.insert_text_word(atom)
    } else {
        table.insert_object_family(name)
    }
}

fn infer_width(rows: &[ParsedRow]) -> usize {
    rows.iter()
        .filter_map(|row| match row {
            ParsedRow::Cells(cells) => Some(fixed_width(cells)),
            ParsedRow::Fill => None,
        })
        .max()
        .unwrap_or(1)
}

fn try_expand_rows(
    rows: Vec<ParsedRow>,
    width: usize,
    height: Option<usize>,
) -> Result<Vec<Vec<Vec<ObjectSpec>>>, DrawError> {
    let fixed_rows = rows
        .iter()
        .filter(|row| matches!(row, ParsedRow::Cells(_)))
        .count();
    let fill_rows = rows.len() - fixed_rows;
    let target_height = height.unwrap_or(fixed_rows + fill_rows);

    if target_height < fixed_rows {
        return Err(DrawError::HeightTooSmall {
            height: target_height,
            fixed_rows,
        });
    }

    let fill_height = if fill_rows == 0 {
        Vec::new()
    } else {
        distribute(target_height - fixed_rows, fill_rows)
    };
    let mut fill_index = 0;
    let mut expanded = Vec::new();

    for row in rows {
        match row {
            ParsedRow::Cells(cells) => expanded.push(try_expand_cells(cells, width)?),
            ParsedRow::Fill => {
                for _ in 0..fill_height[fill_index] {
                    expanded.push(empty_row(width));
                }
                fill_index += 1;
            }
        }
    }

    Ok(expanded)
}

fn try_expand_cells(cells: Vec<CellSpec>, width: usize) -> Result<Vec<Vec<ObjectSpec>>, DrawError> {
    let fixed = fixed_width(&cells);
    let fills = cells
        .iter()
        .filter(|cell| matches!(cell, CellSpec::Fill(_)))
        .count();

    if fixed > width {
        return Err(DrawError::RowTooWide {
            row_width: fixed,
            board_width: width,
        });
    }

    let fill_widths = if fills == 0 {
        Vec::new()
    } else {
        distribute(width - fixed, fills)
    };
    let mut fill_index = 0;
    let mut row = Vec::new();

    for cell in cells {
        match cell {
            CellSpec::Empty => row.push(Vec::new()),
            CellSpec::Objects(objects) => row.push(objects),
            CellSpec::Fill(objects) => {
                for _ in 0..fill_widths[fill_index] {
                    row.push(objects.clone());
                }
                fill_index += 1;
            }
        }
    }

    while row.len() < width {
        row.push(Vec::new());
    }

    Ok(row)
}

fn fixed_width(cells: &[CellSpec]) -> usize {
    cells
        .iter()
        .filter(|cell| !matches!(cell, CellSpec::Fill(_)))
        .count()
}

fn empty_row(width: usize) -> Vec<Vec<ObjectSpec>> {
    vec![Vec::new(); width]
}

fn distribute(total: usize, buckets: usize) -> Vec<usize> {
    let base = total / buckets;
    let extra = total % buckets;

    (0..buckets)
        .map(|index| base + usize::from(index < extra))
        .collect()
}

fn compact(value: &str) -> String {
    value.chars().filter(|ch| !ch.is_whitespace()).collect()
}

fn try_parse_usize(value: &str, name: &str) -> Result<usize, DrawError> {
    value.parse().map_err(|err| DrawError::InvalidInteger {
        name: name.to_string(),
        value: value.to_string(),
        source: err,
    })
}

fn parse_usize(value: &str, name: &str) -> usize {
    try_parse_usize(value, name).expect("draw! parse_usize failed")
}

#[cfg(test)]
mod tests {
    use crate::board::Direction;
    use crate::object::default_object_table;

    #[test]
    fn draw_maps_text_shorthand_and_objects() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            width: 5,
            | . | tBaba | tIs | tYou | .. |,
            | Baba | .. | Flag | . |,
        };

        assert_eq!(board.width, 5);
        assert_eq!(board.height, 2);
        assert!(
            board
                .get(1, 0)
                .unwrap()
                .contains(table.id_of("text_Baba").unwrap())
        );
        assert!(
            board
                .get(0, 1)
                .unwrap()
                .contains(table.id_of("Baba").unwrap())
        );
        assert!(
            board
                .get(3, 1)
                .unwrap()
                .contains(table.id_of("Flag").unwrap())
        );
    }

    #[test]
    fn standalone_fill_rows_expand_to_height() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            width: 3,
            height: 4,
            | Baba | .. |,
            ..,
            | .. | Flag |,
        };

        assert_eq!(board.width, 3);
        assert_eq!(board.height, 4);
        assert!(
            board
                .get(0, 0)
                .unwrap()
                .contains(table.id_of("Baba").unwrap())
        );
        assert!(
            board
                .get(2, 3)
                .unwrap()
                .contains(table.id_of("Flag").unwrap())
        );
    }

    #[test]
    fn draw_inserts_unknown_words_as_objects() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | Belt | tBelt |,
        };

        assert!(table.id_of("Belt").is_some());
        assert!(table.id_of("text_Belt").is_some());
        assert!(
            board
                .get(0, 0)
                .unwrap()
                .contains(table.id_of("Belt").unwrap())
        );
        assert!(
            board
                .get(1, 0)
                .unwrap()
                .contains(table.id_of("text_Belt").unwrap())
        );
    }

    #[test]
    fn draw_supports_direction_prefixes() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | ^Belt | <Belt | vBelt | >Belt |,
        };
        let belt = table.id_of("Belt").unwrap();

        assert_eq!(board.get(0, 0).unwrap().objects[0].id, belt);
        assert_eq!(board.get(0, 0).unwrap().objects[0].direction, Direction::Up);
        assert_eq!(
            board.get(1, 0).unwrap().objects[0].direction,
            Direction::Left
        );
        assert_eq!(
            board.get(2, 0).unwrap().objects[0].direction,
            Direction::Down
        );
        assert_eq!(
            board.get(3, 0).unwrap().objects[0].direction,
            Direction::Right
        );
    }

    #[test]
    fn draw_supports_cell_repetition_and_tight_fill_suffix() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            width: 8,
            | Cliff*3 | .*2 | Wall.. | Flag |,
            | ..*2 | Baba | .. |,
        };
        let cliff = table.id_of("Cliff").unwrap();
        let wall = table.id_of("Wall").unwrap();
        let flag = table.id_of("Flag").unwrap();
        let baba = table.id_of("Baba").unwrap();

        assert_eq!(board.width, 8);
        assert!(board.get(0, 0).unwrap().contains(cliff));
        assert!(board.get(1, 0).unwrap().contains(cliff));
        assert!(board.get(2, 0).unwrap().contains(cliff));
        assert!(board.get(5, 0).unwrap().contains(wall));
        assert!(board.get(6, 0).unwrap().contains(wall));
        assert!(board.get(7, 0).unwrap().contains(flag));
        assert!(board.get(0, 1).unwrap().objects.is_empty());
        assert!(board.get(1, 1).unwrap().objects.is_empty());
        assert!(board.get(2, 1).unwrap().contains(baba));
    }

    #[test]
    fn draw_fill_suffix_repeats_the_prefixed_cell() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            width: 5,
            | Baba | Water.. | Flag |,
        };
        let baba = table.id_of("Baba").unwrap();
        let water = table.id_of("Water").unwrap();
        let flag = table.id_of("Flag").unwrap();

        assert!(board.get(0, 0).unwrap().contains(baba));
        assert!(board.get(1, 0).unwrap().contains(water));
        assert!(board.get(2, 0).unwrap().contains(water));
        assert!(board.get(3, 0).unwrap().contains(water));
        assert!(board.get(4, 0).unwrap().contains(flag));
    }

    #[test]
    fn draw_supports_recursive_text_shorthand() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | ttIs | tttFlag |,
        };

        assert!(
            board
                .get(0, 0)
                .unwrap()
                .contains(table.id_of("text_text_Is").unwrap())
        );
        assert!(
            board
                .get(1, 0)
                .unwrap()
                .contains(table.id_of("text_text_text_Flag").unwrap())
        );
    }

    #[test]
    fn draw_expands_text_rule_shorthand_horizontally() {
        let mut table = default_object_table();
        let board = crate::draw! {
            &mut table;
            | t:Wall Is Not You | . |,
            | t: Wall tIs tPush |,
        };

        assert_eq!(board.width, 5);
        assert!(
            board
                .get(0, 0)
                .unwrap()
                .contains(table.id_of("text_Wall").unwrap())
        );
        assert!(
            board
                .get(1, 0)
                .unwrap()
                .contains(table.id_of("text_Is").unwrap())
        );
        assert!(
            board
                .get(2, 0)
                .unwrap()
                .contains(table.id_of("text_Not").unwrap())
        );
        assert!(
            board
                .get(3, 0)
                .unwrap()
                .contains(table.id_of("text_You").unwrap())
        );
        assert!(board.get(4, 0).unwrap().objects.is_empty());
        assert!(
            board
                .get(0, 1)
                .unwrap()
                .contains(table.id_of("text_Wall").unwrap())
        );
        assert!(
            board
                .get(1, 1)
                .unwrap()
                .contains(table.id_of("text_Is").unwrap())
        );
        assert!(
            board
                .get(2, 1)
                .unwrap()
                .contains(table.id_of("text_Push").unwrap())
        );
    }

    #[test]
    fn test_draw_from_file() {
        use std::fs;

        let test_file = "test_map.baba";

        let content = r#"width: 5,
height: 3,
|tBaba|tIs|tYou||..|,
|Wall|Wall|Wall|Wall|Wall|,
|.|.|.|.|.|,"#;

        fs::write(test_file, content).expect("Failed to write test file");

        let mut table = default_object_table();
        let result = super::draw_from_file(&mut table, test_file);

        assert!(result.is_ok(), "draw_from_file should succeed");
        let board = result.unwrap();
        assert_eq!(board.width, 5);
        assert_eq!(board.height, 3);

        fs::remove_file(test_file).expect("Failed to remove test file");
    }
}
