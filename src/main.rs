mod gui;

use std::error::Error;
use std::io::{self, Write};

use baba_is_rust::board::{Board, BoardObject, Direction};
use baba_is_rust::grammar::try_derive_rules;
use baba_is_rust::level_manager::LevelManager;
use baba_is_rust::object::{
    Complement, Noun, ObjectClass, ObjectId, ObjectTable, Predicate, Property, Rule, RuleCondition,
    default_object_table,
};
use baba_is_rust::simulation::{ControlInput, TurnStatus, step_with_level_entries};

const CELL_WIDTH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UiCommand {
    Input(ControlInput),
    Confirm,
    Reset,
    Undo,
    Redo,
    Quit,
    NextLevel,
    PrevLevel,
    ExitToParent,
    ToggleMenu,
}

#[derive(Debug, Clone)]
struct HistoryState {
    level_index: usize,
    initial_board: Board,
    board: Board,
    turn: usize,
    won: bool,
    infinity_loop: bool,
    parent_stack: Vec<usize>,
    level_entry_icons: Vec<Vec<ObjectId>>,
}

#[derive(Debug)]
struct GameState {
    table: ObjectTable,
    level_manager: LevelManager,
    initial_board: Board,
    board: Board,
    turn: usize,
    won: bool,
    infinity_loop: bool,
    history: Vec<HistoryState>,
    redo: Vec<HistoryState>,
    parent_stack: Vec<usize>,
    level_entry_icons: Vec<Vec<ObjectId>>,
    message: String,
    auto_shift_delay: f32,
    move_duration: f32,
    auto_shift_skip: bool,
}

impl GameState {
    fn new() -> Result<Self, Box<dyn Error>> {
        let mut table = default_object_table();
        let level_manager = LevelManager::new("./maps", &mut table)?;
        let mut initial_board = level_manager
            .current_board()
            .ok_or("No current board found")?
            .clone();

        let level_name = level_manager
            .current_name()
            .unwrap_or("unknown")
            .to_string();
        let level_entry_icons = level_entry_icons(&level_manager, &table);
        apply_level_entry_icons(
            &mut initial_board,
            &table,
            &level_manager,
            &level_entry_icons,
        );

        Ok(Self {
            table,
            level_manager,
            board: initial_board.clone(),
            initial_board,
            turn: 0,
            won: false,
            infinity_loop: false,
            history: Vec::new(),
            redo: Vec::new(),
            parent_stack: Vec::new(),
            level_entry_icons,
            message: format!(
                "Level: {} | w/a/s/d move, Enter confirm, . wait, z undo, r redo, x reset, n/p level, b parent, q quit",
                level_name
            ),
            auto_shift_delay: 0.12,
            move_duration: 0.12,
            auto_shift_skip: false,
        })
    }

    fn snapshot(&self) -> HistoryState {
        HistoryState {
            level_index: self.level_manager.current_index(),
            initial_board: self.initial_board.clone(),
            board: self.board.clone(),
            turn: self.turn,
            won: self.won,
            infinity_loop: self.infinity_loop,
            parent_stack: self.parent_stack.clone(),
            level_entry_icons: self.level_entry_icons.clone(),
        }
    }

    fn restore_snapshot(&mut self, snapshot: HistoryState) {
        self.level_manager.set_level(snapshot.level_index);
        self.initial_board = snapshot.initial_board;
        self.board = snapshot.board;
        self.turn = snapshot.turn;
        self.won = snapshot.won;
        self.infinity_loop = snapshot.infinity_loop;
        self.parent_stack = snapshot.parent_stack;
        self.level_entry_icons = snapshot.level_entry_icons;
    }

    fn record_history(&mut self) {
        self.history.push(self.snapshot());
        self.redo.clear();
    }

    fn fresh_board_for_level(&self, index: usize) -> Option<Board> {
        let mut board = self.level_manager.board_at(index)?.clone();
        apply_level_entry_icons(
            &mut board,
            &self.table,
            &self.level_manager,
            &self.level_entry_icons,
        );
        Some(board)
    }

    fn load_level_index(&mut self, index: usize) -> bool {
        if !self.level_manager.set_level(index) {
            return false;
        }

        let Some(board) = self.fresh_board_for_level(index) else {
            return false;
        };

        self.initial_board = board;
        self.board = self.initial_board.clone();
        self.turn = 0;
        self.won = false;
        self.infinity_loop = false;
        true
    }

    fn reload_current_level(&mut self) -> bool {
        let index = self.level_manager.current_index();
        let Some(board) = self.fresh_board_for_level(index) else {
            return false;
        };

        self.initial_board = board;
        self.board = self.initial_board.clone();
        self.turn = 0;
        self.won = false;
        self.infinity_loop = false;
        true
    }

    fn selected_level_index(&mut self) -> Option<usize> {
        let rules = match try_derive_rules(&self.board, &mut self.table) {
            Ok(rules) => rules,
            Err(_) => {
                self.enter_infinity_loop();
                return None;
            }
        };

        for y in 0..self.board.height {
            for x in 0..self.board.width {
                let Some(cell) = self.board.get(x, y) else {
                    continue;
                };

                let has_select = cell.objects.iter().any(|object| {
                    rules.object_has_property_at(
                        &self.board,
                        &self.table,
                        object.id,
                        x,
                        y,
                        Property::Select,
                    )
                });

                if !has_select {
                    continue;
                }

                for object in &cell.objects {
                    if rules.object_has_property_at(
                        &self.board,
                        &self.table,
                        object.id,
                        x,
                        y,
                        Property::Select,
                    ) {
                        continue;
                    }

                    let index = object.level_entry.or_else(|| {
                        self.table
                            .name(object.id)
                            .and_then(|name| self.level_manager.level_index_by_name(name))
                    });

                    if let Some(index) = index
                        && index != self.level_manager.current_index()
                    {
                        return Some(index);
                    }
                }
            }
        }

        None
    }

    fn level_entry_ids(&self) -> Vec<ObjectId> {
        self.level_entry_icons.iter().flatten().copied().collect()
    }

    fn enter_level_index(&mut self, index: usize) -> bool {
        let parent = self.level_manager.current_index();
        let name = self
            .level_manager
            .name_at(index)
            .unwrap_or("unknown")
            .to_string();

        self.parent_stack.push(parent);

        if self.load_level_index(index) {
            self.message = format!("Entered level: {name}.");
            true
        } else {
            self.parent_stack.pop();
            false
        }
    }

    fn confirm_selected_level(&mut self) -> bool {
        let Some(index) = self.selected_level_index() else {
            self.message = String::from("No selectable level here.");
            return false;
        };

        self.record_history();
        self.enter_level_index(index)
    }

    fn exit_to_parent(&mut self, record_history: bool) -> bool {
        let Some(parent) = self.parent_stack.last().copied() else {
            self.message = String::from("No parent level.");
            return false;
        };

        if record_history {
            self.record_history();
        }

        self.parent_stack.pop();

        if self.load_level_index(parent) {
            self.message = format!(
                "Returned to parent level: {}.",
                self.level_manager.current_name().unwrap_or("unknown")
            );
            true
        } else {
            self.message = String::from("Failed to return to parent level.");
            false
        }
    }

    fn apply_command(&mut self, command: UiCommand) -> bool {
        if self.infinity_loop
            && !matches!(
                command,
                UiCommand::Undo | UiCommand::Quit | UiCommand::ToggleMenu
            )
        {
            self.message = String::from("Infinite Loop. Only undo is available.");
            return false;
        }

        match command {
            UiCommand::ToggleMenu => false,
            UiCommand::Quit => true,
            UiCommand::Confirm => {
                if self.won {
                    self.exit_to_parent(true);
                    return false;
                }

                self.confirm_selected_level();
                false
            }
            UiCommand::Reset => {
                self.record_history();

                if self.reload_current_level() {
                    self.message = String::from("Level reset.");
                } else {
                    self.message = String::from("Level reset failed.");
                }
                false
            }
            UiCommand::Undo => {
                if let Some(previous) = self.history.pop() {
                    self.redo.push(self.snapshot());
                    self.restore_snapshot(previous);
                    self.message = format!("Undo to turn {}.", self.turn);
                } else {
                    self.message = String::from("Nothing to undo.");
                }
                false
            }
            UiCommand::Redo => {
                if let Some(next) = self.redo.pop() {
                    self.history.push(self.snapshot());
                    self.restore_snapshot(next);
                    self.message = format!("Redo to turn {}.", self.turn);
                } else {
                    self.message = String::from("Nothing to redo.");
                }
                false
            }
            UiCommand::NextLevel => {
                self.record_history();
                if self.level_manager.next_level() {
                    if let Some(board) =
                        self.fresh_board_for_level(self.level_manager.current_index())
                    {
                        self.initial_board = board;
                        self.board = self.initial_board.clone();
                        self.turn = 0;
                        self.won = false;
                        self.infinity_loop = false;
                        self.message = format!(
                            "Loaded level: {}",
                            self.level_manager.current_name().unwrap_or("unknown")
                        );
                    }
                } else {
                    self.history.pop();
                    self.message = String::from("No next level.");
                }
                false
            }
            UiCommand::PrevLevel => {
                self.record_history();
                if self.level_manager.prev_level() {
                    if let Some(board) =
                        self.fresh_board_for_level(self.level_manager.current_index())
                    {
                        self.initial_board = board;
                        self.board = self.initial_board.clone();
                        self.turn = 0;
                        self.won = false;
                        self.infinity_loop = false;
                        self.message = format!(
                            "Loaded level: {}",
                            self.level_manager.current_name().unwrap_or("unknown")
                        );
                    }
                } else {
                    self.history.pop();
                    self.message = String::from("No previous level.");
                }
                false
            }
            UiCommand::ExitToParent => {
                self.exit_to_parent(true);
                false
            }
            UiCommand::Input(input) => {
                if self.won {
                    self.message = String::from("Level already won. Press Enter to leave.");
                    return false;
                }

                self.record_history();

                let level_entry_ids = self.level_entry_ids();
                let result =
                    step_with_level_entries(&self.board, &mut self.table, input, &level_entry_ids);
                self.board = result.board;
                self.turn += 1;
                self.won = result.status == TurnStatus::Won;
                self.infinity_loop = result.status == TurnStatus::InfiniteLoop;

                self.message = match result.status {
                    TurnStatus::Continue => format!("Turn {}: {input:?}.", self.turn),
                    TurnStatus::Won => {
                        format!("Turn {}: won at {:?}.", self.turn, result.win_phase)
                    }
                    TurnStatus::LostNoYou => {
                        format!("Turn {}: no You object. You may wait or reset.", self.turn)
                    }
                    TurnStatus::InfiniteLoop => {
                        format!("Turn {}: Infinite Loop. Press z to undo.", self.turn)
                    }
                };

                if !self.won && !self.infinity_loop && self.apply_level_transformation() {
                    return false;
                }

                false
            }
        }
    }

    fn apply_level_transformation(&mut self) -> bool {
        let Some(parent_index) = self.parent_stack.last().copied() else {
            return false;
        };

        let current_index = self.level_manager.current_index();
        let Some(targets) = self.level_transform_targets() else {
            return false;
        };

        self.record_history();
        self.level_entry_icons[current_index] = targets;
        self.parent_stack.pop();

        if self.load_level_index(parent_index) {
            self.message = format!(
                "Level transformed and returned to {}.",
                self.level_manager.current_name().unwrap_or("unknown")
            );
            true
        } else {
            self.message = String::from("Level transformed, but return failed.");
            false
        }
    }

    fn level_transform_targets(&mut self) -> Option<Vec<ObjectId>> {
        let rules = match try_derive_rules(&self.board, &mut self.table) {
            Ok(rules) => rules,
            Err(_) => {
                self.enter_infinity_loop();
                return None;
            }
        };
        let level = self.table.id_of("Level")?;
        let mut targets = Vec::new();
        let mut transformation_blocked = false;

        for (rule, count) in rules.iter_with_counts() {
            if rule.noun != Noun::Object(level)
                || rule.subject_negated
                || !rule.conditions.is_empty()
                || rule.predicate != Predicate::Is
                || rule.complement_negated
            {
                continue;
            }

            let target = match rule.complement {
                Complement::Noun(Noun::Object(id)) if id == level => {
                    transformation_blocked = true;
                    None
                }
                Complement::Noun(Noun::Object(id)) => Some(id),
                Complement::Noun(Noun::Class(ObjectClass::Text)) => {
                    self.table.insert_text_object_for(level)
                }
                Complement::Noun(Noun::Class(ObjectClass::All | ObjectClass::Empty)) => None,
                Complement::Property(_) => None,
            };

            if let Some(target) = target {
                for _ in 0..count {
                    targets.push(target);
                }
            }
        }

        if transformation_blocked || targets.is_empty() {
            None
        } else {
            Some(targets)
        }
    }

    fn enter_infinity_loop(&mut self) {
        self.infinity_loop = true;
        self.won = false;
        self.message = String::from("Infinite Loop. Only undo is available.");
    }
}

fn level_entry_icons(level_manager: &LevelManager, table: &ObjectTable) -> Vec<Vec<ObjectId>> {
    level_manager
        .level_names()
        .map(|name| table.id_of(name).into_iter().collect())
        .collect()
}

fn replace_level_icon(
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

        return true;
    }

    false
}

fn apply_level_entry_icons(
    board: &mut Board,
    table: &ObjectTable,
    level_manager: &LevelManager,
    level_entry_icons: &[Vec<ObjectId>],
) {
    for index in 0..level_manager.level_count() {
        let Some(name) = level_manager.name_at(index) else {
            continue;
        };
        let Some(icons) = level_entry_icons.get(index) else {
            continue;
        };

        replace_level_icon(board, table, index, name, icons);
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = std::env::args().collect::<Vec<_>>();

    if args.iter().any(|arg| arg == "--state-space") {
        let max_nodes = args
            .iter()
            .find_map(|arg| arg.strip_prefix("--state-space-max="))
            .map(str::parse::<usize>)
            .transpose()?
            .unwrap_or(20_000);
        if let Some(threads) = args
            .iter()
            .find_map(|arg| arg.strip_prefix("--state-space-threads="))
            .map(str::parse::<usize>)
            .transpose()?
        {
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build_global()?;
        }
        let files = baba_is_rust::state_space::export_state_space(
            "level3",
            &["level3", "level1-sublevel1"],
            "state_space_level3",
            max_nodes,
        )?;
        println!(
            "state space exported: {} nodes, {} edges{}",
            files.node_count,
            files.edge_count,
            if files.truncated { " (truncated)" } else { "" }
        );
        println!("json: {}", files.json.display());
        println!("dot: {}", files.dot.display());
        println!("gexf: {}", files.gexf.display());
        println!("graphml: {}", files.graphml.display());
        println!("nodes csv: {}", files.nodes_csv.display());
        println!("edges csv: {}", files.edges_csv.display());
        println!("html: {}", files.html.display());
        return Ok(());
    }

    if args.iter().any(|arg| arg == "--gui") {
        gui::run_gui()?;
        return Ok(());
    }

    run_console()?;
    Ok(())
}

fn run_console() -> io::Result<()> {
    let mut game =
        GameState::new().map_err(|e| io::Error::new(io::ErrorKind::Other, format!("{}", e)))?;

    loop {
        render(&game.board, &mut game.table, game.turn, &game.message);

        let Some(commands) = read_commands()? else {
            game.message = String::from("Unknown command. Use w/a/s/d/Enter/./z/r/x/n/p/b/q.");
            continue;
        };

        let mut quit = false;

        for command in commands {
            if game.apply_command(command) {
                quit = true;
                break;
            }
        }

        if quit {
            break;
        }
    }

    Ok(())
}

fn read_commands() -> io::Result<Option<Vec<UiCommand>>> {
    print!("> ");
    io::stdout().flush()?;

    let mut input = String::new();
    io::stdin().read_line(&mut input)?;

    let trimmed = input.trim().to_ascii_lowercase();

    if trimmed.is_empty() {
        return Ok(Some(vec![UiCommand::Confirm]));
    }

    let mut commands = Vec::new();

    for ch in trimmed.chars() {
        let command = match ch {
            'w' => UiCommand::Input(ControlInput::Up),
            's' => UiCommand::Input(ControlInput::Down),
            'a' => UiCommand::Input(ControlInput::Left),
            'd' => UiCommand::Input(ControlInput::Right),
            '.' => UiCommand::Input(ControlInput::Wait),
            'c' => UiCommand::Confirm,
            'z' => UiCommand::Undo,
            'r' => UiCommand::Redo,
            'x' => UiCommand::Reset,
            'n' => UiCommand::NextLevel,
            'p' => UiCommand::PrevLevel,
            'b' => UiCommand::ExitToParent,
            'q' => UiCommand::Quit,
            _ => return Ok(None),
        };

        commands.push(command);
    }

    Ok(Some(commands))
}

fn render(board: &Board, table: &mut ObjectTable, turn: usize, message: &str) {
    print!("\x1B[2J\x1B[H");
    println!("baba_is_rust console");
    println!("{message}");
    println!("turn: {turn}");
    println!();

    print_border(board.width);

    for y in 0..board.height {
        print!("|");
        for x in 0..board.width {
            let label = board
                .get(x, y)
                .map(|cell| cell_label(&cell.objects, table))
                .unwrap_or_default();

            print!("{:^CELL_WIDTH$}|", truncate_cell(&label));
        }
        println!();
        print_border(board.width);
    }

    println!();
    print_rules(board, table);
    println!();
}

fn print_border(width: usize) {
    print!("+");
    for _ in 0..width {
        print!("{:-<CELL_WIDTH$}+", "");
    }
    println!();
}

fn cell_label(objects: &[BoardObject], table: &ObjectTable) -> String {
    if objects.is_empty() {
        return ".".to_string();
    }

    objects
        .iter()
        .filter_map(|object| {
            table
                .name(object.id)
                .map(|name| display_name(name, object.direction))
        })
        .collect::<Vec<_>>()
        .join("+")
}

fn display_name(name: &str, direction: Direction) -> String {
    let name = display_text_name(name).unwrap_or_else(|| name.to_string());

    if name.contains(':') {
        name
    } else {
        format!("{}{name}", direction_marker(direction))
    }
}

fn display_text_name(name: &str) -> Option<String> {
    let mut rest = name;
    let mut depth = 0;

    while let Some(atom) = rest.strip_prefix("text_") {
        depth += 1;
        rest = atom;
    }

    if depth == 0 {
        None
    } else {
        Some(format!("{}:{rest}", "t".repeat(depth)))
    }
}

fn direction_marker(direction: Direction) -> &'static str {
    match direction {
        Direction::Up => "^",
        Direction::Down => "v",
        Direction::Left => "<",
        Direction::Right => ">",
    }
}

fn truncate_cell(label: &str) -> String {
    let max = CELL_WIDTH.saturating_sub(1);

    if label.len() <= max {
        label.to_string()
    } else {
        format!("{}~", &label[..max.saturating_sub(1)])
    }
}

fn print_rules(board: &Board, table: &mut ObjectTable) {
    let rules = match try_derive_rules(board, table) {
        Ok(rules) => rules,
        Err(_) => {
            println!("rules: INFINITE LOOP");
            return;
        }
    };
    let mut active = Vec::new();

    for (rule, count) in rules.iter_with_counts() {
        let count_suffix = if count > 1 {
            format!(" x{count}")
        } else {
            String::new()
        };

        active.push(format!("{}{}", display_rule(&rule, table), count_suffix));
    }

    if active.is_empty() {
        println!("rules: none");
    } else {
        println!("rules:");
        for line in active {
            println!("  {line}");
        }
    }
}

fn display_rule(rule: &Rule, table: &ObjectTable) -> String {
    let mut parts = Vec::new();

    if rule.subject_negated {
        parts.push(String::from("Not"));
    }

    parts.push(display_noun(rule.noun, table));

    for condition in &rule.conditions {
        parts.extend(display_condition(condition, table));
    }

    parts.push(display_predicate(rule.predicate).to_string());

    if rule.complement_negated {
        parts.push(String::from("Not"));
    }

    parts.push(display_complement(rule.complement, table));
    parts.join(" ")
}

fn display_condition(condition: &RuleCondition, table: &ObjectTable) -> Vec<String> {
    match condition {
        RuleCondition::On {
            condition_negated,
            target,
        }
        | RuleCondition::Facing {
            condition_negated,
            target,
        } => {
            let mut parts = Vec::new();

            if *condition_negated {
                parts.push(String::from("Not"));
            }

            parts.push(match condition {
                RuleCondition::On { .. } => String::from("On"),
                RuleCondition::Facing { .. } => String::from("Facing"),
            });

            if target.negated {
                parts.push(String::from("Not"));
            }

            parts.push(display_noun(target.noun, table));
            parts
        }
    }
}

fn display_noun(noun: Noun, table: &ObjectTable) -> String {
    match noun {
        Noun::Object(id) => table.name(id).unwrap_or("<missing>").to_string(),
        Noun::Class(class) => display_class(class).to_string(),
    }
}

fn display_class(class: ObjectClass) -> &'static str {
    match class {
        ObjectClass::Text => "Text",
        ObjectClass::All => "All",
        ObjectClass::Empty => "Empty",
    }
}

fn display_predicate(predicate: Predicate) -> &'static str {
    match predicate {
        Predicate::Is => "Is",
        Predicate::Has => "Has",
        Predicate::Make => "Make",
    }
}

fn display_property(property: Property) -> &'static str {
    match property {
        Property::You => "You",
        Property::Win => "Win",
        Property::Push => "Push",
        Property::Stop => "Stop",
        Property::Shift => "Shift",
        Property::Move => "Move",
        Property::Sink => "Sink",
        Property::Defeat => "Defeat",
        Property::Open => "Open",
        Property::Shut => "Shut",
        Property::Swap => "Swap",
        Property::Tele => "Tele",
        Property::Float => "Float",
        Property::Word => "Word",
        Property::Select => "Select",
        Property::Path => "Path",
        Property::Level => "Level",
    }
}

fn display_complement(complement: Complement, table: &ObjectTable) -> String {
    match complement {
        Complement::Noun(noun) => display_noun(noun, table),
        Complement::Property(property) => display_property(property).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_is_level_has_no_transform_target() {
        let mut game = GameState::new().unwrap();
        game.board = baba_is_rust::draw! {
            &mut game.table;
            | tLevel | tIs | tLevel | .. |,
        };

        assert_eq!(game.level_transform_targets(), None);
    }

    #[test]
    fn level_is_level_blocks_other_level_transforms() {
        let mut game = GameState::new().unwrap();
        game.board = baba_is_rust::draw! {
            &mut game.table;
            | tLevel | tIs | tLevel | .. |,
            | tLevel | tIs | tFlag | .. |,
        };

        assert_eq!(game.level_transform_targets(), None);
    }

    #[test]
    fn level_is_other_noun_still_has_transform_target() {
        let mut game = GameState::new().unwrap();
        game.board = baba_is_rust::draw! {
            &mut game.table;
            | tLevel | tIs | tFlag | .. |,
        };
        let flag = game.table.id_of("Flag").unwrap();

        assert_eq!(game.level_transform_targets(), Some(vec![flag]));
    }

    #[test]
    fn reloading_level_restores_initial_board_state() {
        let mut game = GameState::new().unwrap();
        let index = game
            .level_manager
            .level_index_by_name("level1-sublevel1")
            .unwrap();
        assert!(game.load_level_index(index));

        let initial = game.board.clone();
        let baba = game.table.id_of("Baba").unwrap();

        for cell in &mut game.board.cells {
            cell.objects.retain(|object| object.id != baba);
        }

        assert_ne!(game.board, initial);
        assert!(game.load_level_index(index));
        assert_eq!(game.board, initial);
    }

    #[test]
    fn infinity_loop_blocks_game_commands_but_allows_undo() {
        let mut game = GameState::new().unwrap();
        let initial_board = game.board.clone();

        game.record_history();
        game.turn = 1;
        game.infinity_loop = true;
        assert!(!game.apply_command(UiCommand::Reset));
        assert!(game.infinity_loop);
        assert_eq!(game.turn, 1);

        assert!(!game.apply_command(UiCommand::Undo));
        assert!(!game.infinity_loop);
        assert_eq!(game.turn, 0);
        assert_eq!(game.board, initial_board);
    }

    #[test]
    fn initial_map_has_tagged_level_entries() {
        let game = GameState::new().unwrap();
        let level1 = game.level_manager.level_index_by_name("level1").unwrap();
        let level1_object = game.table.id_of("level1").unwrap();

        assert!(game.board.cells.iter().any(|cell| {
            cell.objects
                .iter()
                .any(|object| object.id == level1_object && object.level_entry == Some(level1))
        }));
    }

    #[test]
    fn level_entry_icon_changes_survive_level_reload() {
        let mut game = GameState::new().unwrap();
        let sublevel = game
            .level_manager
            .level_index_by_name("level1-sublevel1")
            .unwrap();
        let level3 = game.level_manager.level_index_by_name("level3").unwrap();
        let sublevel_object = game.table.id_of("level1-sublevel1").unwrap();
        let flag = game.table.id_of("Flag").unwrap();

        game.level_entry_icons[sublevel] = vec![flag];

        assert!(game.load_level_index(level3));
        assert!(game.board.cells.iter().any(|cell| cell.contains(flag)));
        assert!(
            !game
                .board
                .cells
                .iter()
                .any(|cell| cell.contains(sublevel_object))
        );
    }

    #[test]
    fn transformed_sublevel_rock_can_make_level3_win() {
        let mut game = GameState::new().unwrap();
        let sublevel = game
            .level_manager
            .level_index_by_name("level1-sublevel1")
            .unwrap();
        let level3 = game.level_manager.level_index_by_name("level3").unwrap();
        let baba = game.table.id_of("Baba").unwrap();
        let rock = game.table.id_of("Rock").unwrap();

        game.level_entry_icons[sublevel] = vec![rock];
        assert!(game.load_level_index(level3));

        let target = game
            .board
            .cells
            .iter()
            .position(|cell| cell.contains(rock))
            .unwrap();
        game.board.cells[target]
            .objects
            .push(BoardObject::new(baba));

        let level_entry_ids = game.level_entry_ids();
        let result = step_with_level_entries(
            &game.board,
            &mut game.table,
            ControlInput::Wait,
            &level_entry_ids,
        );

        assert_eq!(result.status, TurnStatus::Won);
    }

    #[test]
    fn transformed_level_entry_identity_does_not_apply_to_plain_same_noun() {
        let mut game = GameState::new().unwrap();
        let sublevel = game
            .level_manager
            .level_index_by_name("level1-sublevel1")
            .unwrap();
        let rock = game.table.id_of("Rock").unwrap();
        let cursor = game.table.id_of("Cursor").unwrap();

        game.level_entry_icons[sublevel] = vec![rock];

        game.board = Board::new(2, 1);
        game.board.add_object(0, 0, BoardObject::new(cursor));
        game.board.add_object(0, 0, BoardObject::new(rock));
        assert_eq!(game.selected_level_index(), None);

        game.board = Board::new(2, 1);
        game.board.add_object(0, 0, BoardObject::new(cursor));
        game.board.add_object(
            0,
            0,
            BoardObject::level_entry(rock, Direction::Right, sublevel),
        );
        assert_eq!(game.selected_level_index(), Some(sublevel));
    }
}
