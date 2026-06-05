use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use baba_is_rust::board::{Board, BoardObject, Direction};
use baba_is_rust::grammar::{inherent_rules_only, try_derive_rules};
use baba_is_rust::level_manager::LevelManager;
use baba_is_rust::object::{
    Complement, Noun, ObjectClass, ObjectId, ObjectTable, Predicate, Property, Rule, RuleCondition,
    Rules, Word,
};
use baba_is_rust::simulation::ControlInput;
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Pos2,
    Rect, Stroke, StrokeKind, TextFormat, TextureHandle, TextureOptions, Vec2, vec2,
};

use super::{GameState, UiCommand};

const BOARD_FRACTION: f32 = 0.8;
const BASE_CELL_SIZE: f32 = 88.0;
fn sprites_dir() -> String {
    std::env::var("BABA_SPRITES_DIR").unwrap_or_else(|_| {
        String::from(
            "C:\\Program Files (x86)\\Steam\\steamapps\\common\\Baba Is You\\Data\\Sprites",
        )
    })
}

pub fn run_gui() -> eframe::Result {
    let mut game = GameState::new().expect("Failed to initialize game");
    game.message = String::from("Ready.");

    let window_size = window_size_for_board(&game.board);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("baba_is_rust")
            .with_inner_size(window_size)
            .with_resizable(false),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        "baba_is_rust",
        options,
        Box::new(|cc| {
            configure_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(GuiApp {
                game,
                menu_open: false,
                move_animation: None,
                sprites: SpriteCache::new(&sprites_dir()),
            }))
        }),
    )
}

fn configure_fonts(ctx: &egui::Context) {
    let Some(bytes) = preferred_font_bytes() else {
        return;
    };

    let mut fonts = FontDefinitions::default();
    let name = "preferred_mono".to_string();

    fonts
        .font_data
        .insert(name.clone(), Arc::new(FontData::from_owned(bytes)));

    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, name.clone());
    }

    ctx.set_fonts(fonts);
}

fn preferred_font_bytes() -> Option<Vec<u8>> {
    if let Ok(custom) = std::env::var("BABA_FONT_PATH") {
        return fs::read(custom).ok();
    }

    let fonts_dir =
        std::env::var("BABA_FONTS_DIR").unwrap_or_else(|_| String::from("C:\\Windows\\Fonts"));

    [
        "JetBrainsMonoNerdFontMono-Regular.ttf",
        "JetBrainsMonoNerdFont-Regular.ttf",
        "CascadiaMono.ttf",
        "CascadiaCode.ttf",
        "consola.ttf",
    ]
    .into_iter()
    .find_map(|name| fs::read(Path::new(&fonts_dir).join(name)).ok())
}

struct GuiApp {
    game: GameState,
    menu_open: bool,
    move_animation: Option<MoveAnimation>,
    sprites: SpriteCache,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ObjectOccurrenceKey {
    x: usize,
    y: usize,
    index: usize,
}

#[derive(Debug, Clone, Copy)]
struct PreviousOccurrence {
    object: BoardObject,
    x: usize,
    y: usize,
    used: bool,
}

#[derive(Debug, Clone)]
struct MoveAnimation {
    to: Board,
    origins: HashMap<ObjectOccurrenceKey, (usize, usize)>,
    started_at: f64,
    duration: f32,
}

impl MoveAnimation {
    fn new(from: Board, to: Board, started_at: f64, duration: f32) -> Option<Self> {
        if duration <= 0.0 || from == to || from.width != to.width || from.height != to.height {
            return None;
        }

        Some(Self {
            origins: animation_origins(&from, &to),
            to,
            started_at,
            duration,
        })
    }

    fn matches_board(&self, board: &Board) -> bool {
        self.to == *board
    }

    fn progress(&self, now: f64) -> f32 {
        ((now - self.started_at) as f32 / self.duration).clamp(0.0, 1.0)
    }

    fn is_finished(&self, now: f64) -> bool {
        self.progress(now) >= 1.0
    }

    fn origin_for(&self, x: usize, y: usize, index: usize) -> Option<(usize, usize)> {
        self.origins
            .get(&ObjectOccurrenceKey { x, y, index })
            .copied()
            .filter(|origin| *origin != (x, y))
    }
}

fn animation_origins(from: &Board, to: &Board) -> HashMap<ObjectOccurrenceKey, (usize, usize)> {
    let mut previous = previous_occurrences(from);
    let mut origins = HashMap::new();

    for y in 0..to.height {
        for x in 0..to.width {
            let Some(cell) = to.get(x, y) else {
                continue;
            };

            for (index, object) in cell.objects.iter().enumerate() {
                let key = ObjectOccurrenceKey { x, y, index };
                let Some(previous_index) = best_previous_occurrence(&previous, *object, x, y)
                else {
                    origins.insert(key, (x, y));
                    continue;
                };

                let origin = (previous[previous_index].x, previous[previous_index].y);
                previous[previous_index].used = true;
                origins.insert(key, origin);
            }
        }
    }

    origins
}

fn previous_occurrences(board: &Board) -> Vec<PreviousOccurrence> {
    let mut occurrences = Vec::new();

    for y in 0..board.height {
        for x in 0..board.width {
            let Some(cell) = board.get(x, y) else {
                continue;
            };

            for &object in &cell.objects {
                occurrences.push(PreviousOccurrence {
                    object,
                    x,
                    y,
                    used: false,
                });
            }
        }
    }

    occurrences
}

fn best_previous_occurrence(
    previous: &[PreviousOccurrence],
    object: BoardObject,
    x: usize,
    y: usize,
) -> Option<usize> {
    if let Some((index, _)) = previous
        .iter()
        .enumerate()
        .find(|(_, candidate)| !candidate.used && candidate.object.same_instance(object))
    {
        return Some(index);
    }

    previous
        .iter()
        .enumerate()
        .filter(|(_, candidate)| !candidate.used && candidate.object.id == object.id)
        .min_by_key(|(_, candidate)| {
            (
                candidate.x.abs_diff(x) + candidate.y.abs_diff(y),
                usize::from(candidate.object.direction != object.direction),
            )
        })
        .map(|(index, _)| index)
}

impl eframe::App for GuiApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.handle_input(ui.ctx());

        let full_rect = ui.max_rect();
        let painter = ui.painter();
        painter.rect_filled(full_rect, CornerRadius::ZERO, Color32::from_rgb(18, 18, 18));

        let (rules, rule_lines) = if self.game.infinity_loop {
            (
                inherent_rules_only(&self.game.table),
                vec![String::from("INFINITE LOOP")],
            )
        } else {
            match try_derive_rules(&self.game.board, &mut self.game.table) {
                Ok(rules) => {
                    let lines = rule_lines(&rules, &self.game.table);
                    (rules, lines)
                }
                Err(_) => {
                    self.game.infinity_loop = true;
                    self.game.won = false;
                    self.game.message = String::from("Infinite Loop. Press z to undo.");
                    (
                        inherent_rules_only(&self.game.table),
                        vec![String::from("INFINITE LOOP")],
                    )
                }
            }
        };
        let level_context = LevelRenderContext::new(
            &self.game.level_manager,
            &self.game.table,
            &self.game.level_entry_icons,
        );
        let board_rect = board_rect(full_rect, &self.game.board);
        let animation_time = ui.ctx().input(|input| input.time);
        self.finish_move_animation(animation_time);
        let move_animation = self
            .move_animation
            .as_ref()
            .filter(|animation| animation.matches_board(&self.game.board));
        draw_board(
            ui.ctx(),
            painter,
            board_rect,
            &self.game.board,
            &mut self.game.table,
            &rules,
            &level_context,
            move_animation,
            &mut self.sprites,
            self.game.turn,
            animation_time,
        );
        draw_rules(painter, full_rect, board_rect, &rule_lines);
        draw_status(painter, full_rect, &self.game.message, self.game.turn);

        if self.menu_open {
            self.draw_menu(ui.ctx());
        }

        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }
}

impl GuiApp {
    fn handle_input(&mut self, ctx: &egui::Context) {
        let commands = ctx.input(|input| {
            let mut commands = Vec::new();

            if input.key_pressed(egui::Key::Escape) {
                commands.push(UiCommand::ToggleMenu);
                return commands;
            }

            if self.menu_open {
                return commands;
            }

            if input.key_pressed(egui::Key::W) || input.key_pressed(egui::Key::ArrowUp) {
                commands.push(UiCommand::Input(ControlInput::Up));
            }
            if input.key_pressed(egui::Key::S) || input.key_pressed(egui::Key::ArrowDown) {
                commands.push(UiCommand::Input(ControlInput::Down));
            }
            if input.key_pressed(egui::Key::A) || input.key_pressed(egui::Key::ArrowLeft) {
                commands.push(UiCommand::Input(ControlInput::Left));
            }
            if input.key_pressed(egui::Key::D) || input.key_pressed(egui::Key::ArrowRight) {
                commands.push(UiCommand::Input(ControlInput::Right));
            }
            if input.key_pressed(egui::Key::Enter) {
                commands.push(UiCommand::Confirm);
            }
            if input.key_pressed(egui::Key::Space) {
                commands.push(UiCommand::Input(ControlInput::Wait));
            }
            if input.key_pressed(egui::Key::Z) {
                commands.push(UiCommand::Undo);
            }
            if input.key_pressed(egui::Key::R) {
                commands.push(UiCommand::Redo);
            }
            if input.key_pressed(egui::Key::Q) {
                commands.push(UiCommand::Quit);
            }

            commands
        });

        for command in commands {
            match command {
                UiCommand::ToggleMenu => self.menu_open = !self.menu_open,
                _ => {
                    let should_animate = matches!(command, UiCommand::Input(_));
                    let before_board = should_animate.then(|| self.game.board.clone());
                    let started_at = ctx.input(|input| input.time);

                    if self.game.apply_command(command) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        break;
                    }

                    if let Some(before_board) = before_board {
                        self.start_move_animation(before_board, started_at);
                    }
                }
            }
        }
    }

    fn start_move_animation(&mut self, from: Board, started_at: f64) {
        self.move_animation = MoveAnimation::new(
            from,
            self.game.board.clone(),
            started_at,
            self.game.move_duration,
        );
    }

    fn finish_move_animation(&mut self, now: f64) {
        if self.move_animation.as_ref().is_some_and(|animation| {
            animation.is_finished(now) || !animation.matches_board(&self.game.board)
        }) {
            self.move_animation = None;
        }
    }

    fn draw_menu(&mut self, ctx: &egui::Context) {
        egui::Area::new(egui::Id::new("overlay_menu"))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(Color32::from_rgb(28, 28, 30))
                    .stroke(Stroke::new(1.0, Color32::from_gray(92)))
                    .inner_margin(egui::Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_width(360.0);
                        ui.heading("Menu");
                        ui.separator();
                        ui.label(format!(
                            "Level: {}",
                            self.game.level_manager.current_name().unwrap_or("unknown")
                        ));

                        if let Some(parent) = self.game.parent_stack.last().copied() {
                            ui.label(format!(
                                "Parent: {}",
                                self.game.level_manager.name_at(parent).unwrap_or("unknown")
                            ));
                        } else {
                            ui.label("Parent: none");
                        }

                        ui.add_space(8.0);

                        if ui.button("Resume").clicked() {
                            self.menu_open = false;
                        }

                        if ui.button("Return to parent level").clicked() {
                            self.game.apply_command(UiCommand::ExitToParent);
                            self.menu_open = false;
                        }

                        ui.horizontal(|ui| {
                            if ui.button("Undo").clicked() {
                                self.game.apply_command(UiCommand::Undo);
                            }
                            if ui.button("Redo").clicked() {
                                self.game.apply_command(UiCommand::Redo);
                            }
                            if ui.button("Reset").clicked() {
                                self.game.apply_command(UiCommand::Reset);
                            }
                        });

                        ui.separator();
                        ui.label("Input");
                        ui.add(
                            egui::Slider::new(&mut self.game.auto_shift_delay, 0.0..=1.0)
                                .text("Auto Shift Delay"),
                        );
                        ui.add(
                            egui::Slider::new(&mut self.game.move_duration, 0.0..=0.5)
                                .text("Move Duration"),
                        );
                        ui.checkbox(&mut self.game.auto_shift_skip, "Auto Shift Skip");

                        ui.separator();

                        if ui.button("Quit").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
            });
    }
}

fn window_size_for_board(board: &Board) -> Vec2 {
    vec2(
        board.width as f32 * BASE_CELL_SIZE / BOARD_FRACTION,
        board.height as f32 * BASE_CELL_SIZE / BOARD_FRACTION,
    )
}

fn board_rect(window_rect: Rect, board: &Board) -> Rect {
    let max_size = window_rect.size() * BOARD_FRACTION;
    let cell_size = (max_size.x / board.width as f32)
        .min(max_size.y / board.height as f32)
        .floor();
    let size = vec2(
        cell_size * board.width as f32,
        cell_size * board.height as f32,
    );

    Rect::from_center_size(window_rect.center(), size)
}

#[derive(Debug, Clone)]
struct LevelEntryVisual {
    label: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct LevelRenderContext {
    entries: HashMap<ObjectId, LevelEntryVisual>,
    labels: HashMap<usize, Option<String>>,
    default_ids: HashMap<usize, ObjectId>,
}

impl LevelRenderContext {
    fn new(
        level_manager: &LevelManager,
        table: &ObjectTable,
        level_entry_icons: &[Vec<ObjectId>],
    ) -> Self {
        let mut context = Self::default();

        if let Some(level) = table.id_of("Level") {
            context
                .entries
                .insert(level, LevelEntryVisual { label: None });
        }

        for index in 0..level_manager.level_count() {
            let Some(name) = level_manager.name_at(index) else {
                continue;
            };

            let default_id = table.id_of(name);
            context.labels.insert(index, level_label(index, name));
            if let Some(default_id) = default_id {
                context.default_ids.insert(index, default_id);
                context.entries.insert(
                    default_id,
                    LevelEntryVisual {
                        label: level_label(index, name),
                    },
                );
            }

            let Some(icons) = level_entry_icons.get(index) else {
                continue;
            };

            for &icon in icons {
                let Some(icon_name) = table.name(icon) else {
                    continue;
                };
                let Some(icon_index) = level_manager.level_index_by_name(icon_name) else {
                    continue;
                };

                context.entries.entry(icon).or_insert(LevelEntryVisual {
                    label: level_label(icon_index, icon_name),
                });
            }
        }

        context
    }

    fn entry_for(&self, object: BoardObject) -> Option<LevelEntryVisual> {
        if let Some(level_index) = object.level_entry
            && self.entries.contains_key(&object.id)
        {
            return Some(LevelEntryVisual {
                label: self.labels.get(&level_index).cloned().flatten(),
            });
        }

        self.entries.get(&object.id).cloned()
    }

    fn has_transformed_border(&self, object: BoardObject) -> bool {
        let Some(level_index) = object.level_entry else {
            return false;
        };

        self.default_ids
            .get(&level_index)
            .is_some_and(|&default_id| default_id != object.id)
    }
}

fn level_label(index: usize, name: &str) -> Option<String> {
    if name.eq_ignore_ascii_case("map") {
        return Some(String::from("MAP"));
    }

    match name {
        "level1" => return Some(String::from("01")),
        "level2" => return Some(String::from("**")),
        "level3" => return Some(String::from("C")),
        _ => {}
    }

    if let Some(number) = name
        .strip_prefix("level")
        .and_then(|rest| rest.parse::<usize>().ok())
    {
        return Some(format!("{number:02}"));
    }

    if name.contains("sublevel") {
        return Some(String::from("SUB"));
    }

    let label = name
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect::<String>();

    if label.is_empty() {
        Some(format!("{:02}", index + 1))
    } else {
        Some(label)
    }
}

fn draw_board(
    ctx: &egui::Context,
    painter: &egui::Painter,
    rect: Rect,
    board: &Board,
    table: &mut ObjectTable,
    rules: &Rules,
    level_context: &LevelRenderContext,
    move_animation: Option<&MoveAnimation>,
    sprites: &mut SpriteCache,
    turn: usize,
    animation_time: f64,
) {
    let cell_size = rect.width() / board.width as f32;
    let active_text_cells = active_text_cells(board, table);

    for y in 0..board.height {
        for x in 0..board.width {
            let cell_rect = Rect::from_min_size(
                Pos2::new(
                    rect.left() + x as f32 * cell_size,
                    rect.top() + y as f32 * cell_size,
                ),
                Vec2::splat(cell_size),
            );

            painter.rect_filled(cell_rect, CornerRadius::ZERO, Color32::BLACK);

            if let Some(cell) = board.get(x, y) {
                draw_objects(
                    ctx,
                    painter,
                    cell_rect,
                    &cell.objects,
                    table,
                    rules,
                    level_context,
                    move_animation,
                    board,
                    x,
                    y,
                    sprites,
                    turn,
                    animation_time,
                    active_text_cells.contains(&(x, y)),
                );
            }
        }
    }

    draw_grid(painter, rect, board, cell_size);
}

fn draw_grid(painter: &egui::Painter, rect: Rect, board: &Board, cell_size: f32) {
    let stroke = Stroke::new(1.0, Color32::from_gray(42));

    for x in 0..=board.width {
        let line_x = rect.left() + x as f32 * cell_size;
        painter.line_segment(
            [
                Pos2::new(line_x, rect.top()),
                Pos2::new(line_x, rect.bottom()),
            ],
            stroke,
        );
    }

    for y in 0..=board.height {
        let line_y = rect.top() + y as f32 * cell_size;
        painter.line_segment(
            [
                Pos2::new(rect.left(), line_y),
                Pos2::new(rect.right(), line_y),
            ],
            stroke,
        );
    }
}

fn draw_level_entry(
    painter: &egui::Painter,
    cell_rect: Rect,
    level_entry: &LevelEntryVisual,
    alpha: u8,
) {
    let rect = cell_rect.shrink2(vec2(cell_rect.width() * 0.12, cell_rect.height() * 0.12));
    let radius = CornerRadius::same(8);

    painter.rect_filled(rect, radius, with_alpha(level_fill_color(), alpha));
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(2.0, Color32::from_white_alpha(alpha)),
        StrokeKind::Inside,
    );

    if let Some(label) = &level_entry.label {
        draw_centered_text(
            painter,
            rect.shrink(4.0),
            label,
            Color32::from_white_alpha(alpha),
            false,
        );
    }
}

fn draw_transformed_border(painter: &egui::Painter, cell_rect: Rect, alpha: u8) {
    let rect = cell_rect.shrink2(vec2(cell_rect.width() * 0.055, cell_rect.height() * 0.055));
    let border_alpha = ((alpha as u16 * 155) / 255) as u8;

    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(
            3.0,
            Color32::from_rgba_unmultiplied(255, 120, 205, border_alpha),
        ),
        StrokeKind::Inside,
    );
}

fn animated_cell_rect(
    current_rect: Rect,
    move_animation: Option<&MoveAnimation>,
    animation_time: f64,
    x: usize,
    y: usize,
    index: usize,
) -> Rect {
    let Some(animation) = move_animation else {
        return current_rect;
    };
    let Some((from_x, from_y)) = animation.origin_for(x, y, index) else {
        return current_rect;
    };

    let progress = animation.progress(animation_time);
    let offset = vec2(
        (from_x as f32 - x as f32) * current_rect.width(),
        (from_y as f32 - y as f32) * current_rect.height(),
    );
    let origin_min = current_rect.min + offset;
    let min = origin_min + (current_rect.min - origin_min) * progress;

    Rect::from_min_size(min, current_rect.size())
}

fn draw_objects(
    ctx: &egui::Context,
    painter: &egui::Painter,
    cell_rect: Rect,
    objects: &[BoardObject],
    table: &mut ObjectTable,
    rules: &Rules,
    level_context: &LevelRenderContext,
    move_animation: Option<&MoveAnimation>,
    board: &Board,
    x: usize,
    y: usize,
    sprites: &mut SpriteCache,
    turn: usize,
    animation_time: f64,
    active_text_cell: bool,
) {
    if objects.is_empty() {
        return;
    }

    let mut ordered = objects.iter().enumerate().collect::<Vec<_>>();
    ordered.sort_by_key(|(index, object)| {
        (
            rules.object_has_property_at(board, table, object.id, x, y, Property::Float),
            *index,
        )
    });

    for (index, object) in ordered {
        let line_rect = animated_cell_rect(cell_rect, move_animation, animation_time, x, y, index);
        let sprite_base = sprite_base_for_object(*object, table);
        let alpha = object_alpha(*object, table, active_text_cell);
        let name = table.name(object.id).unwrap_or("<missing>").to_string();

        if let Some(level_entry) = level_context.entry_for(*object) {
            draw_level_entry(painter, line_rect, &level_entry, alpha);
            if level_context.has_transformed_border(*object) {
                draw_transformed_border(painter, line_rect, alpha);
            }
            if object_direction_is_semantic(board, table, rules, *object, x, y) {
                draw_direction_arrow(painter, line_rect, object.direction);
            }
            continue;
        }

        if let Some(texture) = sprites.texture_for(ctx, &sprite_base, turn, animation_time) {
            let sprite_rect = sprite_rect_for(line_rect, texture.size_vec2());
            painter.image(
                texture.id(),
                sprite_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                sprite_tint_for_object(*object, table, &name, alpha),
            );
            if level_context.has_transformed_border(*object) {
                draw_transformed_border(painter, line_rect, alpha);
            }
            if object_direction_is_semantic(board, table, rules, *object, x, y) {
                draw_direction_arrow(painter, line_rect, object.direction);
            }
            continue;
        }

        let mut visual = object_visual(*object, table);
        visual.color = with_alpha(visual.color, alpha);

        if visual.white_backing {
            painter.rect_filled(
                line_rect.shrink2(vec2(cell_rect.width() * 0.08, cell_rect.height() * 0.16)),
                CornerRadius::ZERO,
                Color32::from_white_alpha(alpha),
            );
        }

        draw_centered_text(
            painter,
            line_rect,
            &visual.label,
            visual.color,
            visual.italic,
        );

        if level_context.has_transformed_border(*object) {
            draw_transformed_border(painter, line_rect, alpha);
        }

        if object_direction_is_semantic(board, table, rules, *object, x, y) {
            draw_direction_arrow(painter, line_rect, object.direction);
        }
    }
}

fn object_direction_is_semantic(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    object: BoardObject,
    x: usize,
    y: usize,
) -> bool {
    rules.object_has_property_at(board, table, object.id, x, y, Property::Shift)
        || rules.object_has_property_at(board, table, object.id, x, y, Property::Move)
        || rules.iter().any(|rule| {
            rule.subject_matches_object(table, object.id)
                && rule
                    .conditions
                    .iter()
                    .any(|condition| matches!(condition, RuleCondition::Facing { .. }))
        })
}

fn draw_direction_arrow(painter: &egui::Painter, rect: Rect, direction: Direction) {
    let center = rect.center();
    let len = rect.width().min(rect.height()) * 0.33;
    let head = len * 0.38;
    let stroke = Stroke::new(2.0, Color32::from_rgba_unmultiplied(150, 230, 255, 145));
    let vector = match direction {
        Direction::Up => vec2(0.0, -1.0),
        Direction::Down => vec2(0.0, 1.0),
        Direction::Left => vec2(-1.0, 0.0),
        Direction::Right => vec2(1.0, 0.0),
    };
    let perp = vec2(-vector.y, vector.x);
    let tip = center + vector * len;
    let tail = center - vector * len * 0.45;

    painter.line_segment([tail, tip], stroke);
    painter.line_segment([tip, tip - vector * head + perp * head * 0.55], stroke);
    painter.line_segment([tip, tip - vector * head - perp * head * 0.55], stroke);
}

fn draw_centered_text(
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    color: Color32,
    italic: bool,
) {
    let font_size = font_size_for(label, rect);
    let mut format = TextFormat::simple(FontId::new(font_size, FontFamily::Monospace), color);
    format.italics = italic;

    let galley = painter.layout_job(egui::text::LayoutJob::simple_format(
        label.to_string(),
        format,
    ));
    let pos = rect.center() - galley.size() * 0.5;

    painter.galley(pos, galley, color);
}

fn font_size_for(label: &str, rect: Rect) -> f32 {
    let chars = label.chars().count().max(1) as f32;
    let by_width = rect.width() * 0.86 / (chars * 0.56);
    let by_height = rect.height() * 0.72;

    by_width.min(by_height).clamp(7.0, 34.0)
}

fn draw_status(painter: &egui::Painter, full_rect: Rect, message: &str, turn: usize) {
    let status = format!("turn {turn} | {message}");
    let rect = Rect::from_center_size(
        Pos2::new(
            full_rect.center().x,
            full_rect.bottom() - full_rect.height() * 0.04,
        ),
        vec2(full_rect.width() * 0.88, full_rect.height() * 0.07),
    );

    draw_centered_text(painter, rect, &status, Color32::from_gray(210), false);
}

fn draw_rules(painter: &egui::Painter, full_rect: Rect, board_rect: Rect, lines: &[String]) {
    let right_margin = full_rect.right() - board_rect.right();
    let left_margin = board_rect.left() - full_rect.left();
    let use_right = right_margin >= left_margin;
    let panel_width = right_margin.max(left_margin) - 24.0;

    if panel_width < 90.0 {
        return;
    }

    let x = if use_right {
        board_rect.right() + 12.0
    } else {
        full_rect.left() + 12.0
    };
    let top = board_rect.top();
    let line_height = (full_rect.height() * 0.022).clamp(12.0, 22.0);
    let title_rect = Rect::from_min_size(Pos2::new(x, top), vec2(panel_width, line_height));

    draw_left_text(painter, title_rect, "rules", Color32::from_gray(230), false);

    for (index, line) in lines.iter().take(18).enumerate() {
        let rect = Rect::from_min_size(
            Pos2::new(x, top + line_height * (index as f32 + 1.25)),
            vec2(panel_width, line_height),
        );

        draw_left_text(painter, rect, line, Color32::from_gray(190), false);
    }
}

fn draw_left_text(painter: &egui::Painter, rect: Rect, label: &str, color: Color32, italic: bool) {
    let font_size = (rect.height() * 0.76).clamp(8.0, 18.0);
    let mut format = TextFormat::simple(FontId::new(font_size, FontFamily::Monospace), color);
    format.italics = italic;
    let galley = painter.layout_job(egui::text::LayoutJob::simple_format(
        label.to_string(),
        format,
    ));

    painter.galley(
        rect.left_center() - vec2(0.0, galley.size().y * 0.5),
        galley,
        color,
    );
}

#[derive(Debug, Clone, Default)]
struct CellWordKinds {
    noun: bool,
    predicate: bool,
    complement: bool,
    not: bool,
    on: bool,
    and: bool,
}

impl CellWordKinds {
    fn from_cell(objects: &[BoardObject], table: &mut ObjectTable) -> Self {
        let mut kinds = Self::default();

        for object in objects {
            if !table.is_text_object(object.id) {
                continue;
            }

            let Some(word) = table.inherent_text_word_or_insert(object.id) else {
                continue;
            };

            match word {
                Word::Noun(_) => {
                    kinds.noun = true;
                    kinds.complement = true;
                }
                Word::Predicate(_) => kinds.predicate = true,
                Word::Property(_) => kinds.complement = true,
                Word::Modifier(_) => kinds.not = true,
                Word::ConditionPredicate(_) => kinds.on = true,
                Word::Connector(_) => kinds.and = true,
            }
        }

        kinds
    }

    fn has_any(&self) -> bool {
        self.noun || self.predicate || self.complement || self.not || self.on || self.and
    }
}

fn active_text_cells(board: &Board, table: &mut ObjectTable) -> HashSet<(usize, usize)> {
    let mut words = vec![CellWordKinds::default(); board.width * board.height];

    for y in 0..board.height {
        for x in 0..board.width {
            let Some(cell) = board.get(x, y) else {
                continue;
            };
            let index = y * board.width + x;
            words[index] = CellWordKinds::from_cell(&cell.objects, table);
        }
    }

    let mut active = HashSet::new();

    for y in 0..board.height {
        for x in 0..board.width {
            collect_active_rule_cells(board, &words, x, y, 1, 0, &mut active);
            collect_active_rule_cells(board, &words, x, y, 0, 1, &mut active);
        }
    }

    active
}

fn collect_active_rule_cells(
    board: &Board,
    words: &[CellWordKinds],
    x: usize,
    y: usize,
    dx: usize,
    dy: usize,
    active: &mut HashSet<(usize, usize)>,
) {
    let Some(end) = active_rule_end(board, words, x, y, dx, dy) else {
        return;
    };

    let mut current_x = x;
    let mut current_y = y;

    loop {
        active.insert((current_x, current_y));

        if (current_x, current_y) == end {
            break;
        }

        let Some((next_x, next_y)) = advance_cell(board, current_x, current_y, dx, dy) else {
            break;
        };

        current_x = next_x;
        current_y = next_y;
    }
}

fn active_rule_end(
    board: &Board,
    words: &[CellWordKinds],
    x: usize,
    y: usize,
    dx: usize,
    dy: usize,
) -> Option<(usize, usize)> {
    let mut cursor = Some((x, y));
    cursor = consume_noun_phrase(board, words, cursor, dx, dy)?;

    loop {
        let Some((cx, cy)) = cursor else {
            return None;
        };
        let Some(kind) = word_kind(board, words, cx, cy) else {
            return None;
        };

        if kind.and {
            let noun_start = advance_cell(board, cx, cy, dx, dy);
            if let Some(after_noun) = consume_noun_phrase(board, words, noun_start, dx, dy) {
                cursor = after_noun;
                continue;
            }
        }

        let condition_start = if kind.not {
            advance_cell(board, cx, cy, dx, dy)
        } else {
            cursor
        };

        if let Some((on_x, on_y)) = condition_start
            && word_kind(board, words, on_x, on_y).is_some_and(|kind| kind.on)
        {
            let noun_start = advance_cell(board, on_x, on_y, dx, dy);
            if let Some(after_noun) = consume_noun_phrase(board, words, noun_start, dx, dy) {
                cursor = after_noun;
                continue;
            }
        }

        break;
    }

    let Some((px, py)) = cursor else {
        return None;
    };
    if !word_kind(board, words, px, py).is_some_and(|kind| kind.predicate) {
        return None;
    }

    let mut cursor = advance_cell(board, px, py, dx, dy);
    let mut last_complement = None;

    loop {
        cursor = consume_not_prefix(board, words, cursor, dx, dy);
        let Some((cx, cy)) = cursor else {
            break;
        };
        let Some(kind) = word_kind(board, words, cx, cy) else {
            break;
        };

        if !kind.complement {
            break;
        }

        last_complement = Some((cx, cy));
        cursor = advance_cell(board, cx, cy, dx, dy);

        let Some((and_x, and_y)) = cursor else {
            break;
        };
        if !word_kind(board, words, and_x, and_y).is_some_and(|kind| kind.and) {
            break;
        }

        let after_and = advance_cell(board, and_x, and_y, dx, dy);
        if let Some((next_x, next_y)) = after_and
            && word_kind(board, words, next_x, next_y).is_some_and(|kind| kind.predicate)
        {
            cursor = advance_cell(board, next_x, next_y, dx, dy);
        } else {
            cursor = after_and;
        }
    }

    last_complement
}

fn consume_noun_phrase(
    board: &Board,
    words: &[CellWordKinds],
    cursor: Option<(usize, usize)>,
    dx: usize,
    dy: usize,
) -> Option<Option<(usize, usize)>> {
    let cursor = consume_not_prefix(board, words, cursor, dx, dy);
    let (x, y) = cursor?;

    if word_kind(board, words, x, y).is_some_and(|kind| kind.noun) {
        Some(advance_cell(board, x, y, dx, dy))
    } else {
        None
    }
}

fn consume_not_prefix(
    board: &Board,
    words: &[CellWordKinds],
    mut cursor: Option<(usize, usize)>,
    dx: usize,
    dy: usize,
) -> Option<(usize, usize)> {
    while let Some((x, y)) = cursor {
        if !word_kind(board, words, x, y).is_some_and(|kind| kind.not) {
            break;
        }

        cursor = advance_cell(board, x, y, dx, dy);
    }

    cursor
}

fn word_kind<'a>(
    board: &Board,
    words: &'a [CellWordKinds],
    x: usize,
    y: usize,
) -> Option<&'a CellWordKinds> {
    let index = board.index(x, y)?;
    let kind = &words[index];

    if kind.has_any() { Some(kind) } else { None }
}

fn advance_cell(board: &Board, x: usize, y: usize, dx: usize, dy: usize) -> Option<(usize, usize)> {
    let next_x = x.checked_add(dx)?;
    let next_y = y.checked_add(dy)?;

    board.index(next_x, next_y).map(|_| (next_x, next_y))
}

fn rule_lines(rules: &Rules, table: &ObjectTable) -> Vec<String> {
    let mut lines = Vec::new();

    for (rule, count) in rules.iter_with_counts() {
        let count_suffix = if count > 1 {
            format!(" x{count}")
        } else {
            String::new()
        };

        lines.push(format!("{}{}", display_rule(&rule, table), count_suffix));
    }

    lines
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

fn display_complement(complement: Complement, table: &ObjectTable) -> String {
    match complement {
        Complement::Noun(noun) => display_noun(noun, table),
        Complement::Property(property) => display_property(property).to_string(),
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

#[derive(Default)]
struct SpriteCache {
    sets: HashMap<String, SpriteSet>,
    textures: HashMap<PathBuf, TextureHandle>,
}

#[derive(Debug, Default)]
struct SpriteSet {
    frames: BTreeMap<u32, BTreeMap<u32, PathBuf>>,
}

impl SpriteSet {
    fn path_for(&self, animation_time: f64) -> Option<PathBuf> {
        let num1 = *self.frames.keys().next()?;
        let num2_values = self.num2_values();
        let num2 =
            *num2_values.get(((animation_time / 0.5).floor() as usize) % num2_values.len())?;

        if let Some(path) = self.frames.get(&num1).and_then(|frames| frames.get(&num2)) {
            return Some(path.clone());
        }

        if let Some(path) = self
            .frames
            .get(&num1)
            .and_then(|frames| frames.values().next())
        {
            return Some(path.clone());
        }

        self.frames
            .values()
            .find_map(|frames| frames.get(&num2).or_else(|| frames.values().next()))
            .cloned()
    }

    fn num2_values(&self) -> Vec<u32> {
        let mut values = Vec::new();

        for frames in self.frames.values() {
            for &num2 in frames.keys() {
                if !values.contains(&num2) {
                    values.push(num2);
                }
            }
        }

        values.sort_unstable();
        values
    }
}

impl SpriteCache {
    fn new(path: &str) -> Self {
        let root = Path::new(path);
        let mut cache = Self::default();

        let Ok(entries) = fs::read_dir(root) else {
            return cache;
        };

        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("png") {
                continue;
            }

            let Some((base, num1, num2)) = parse_sprite_name(&path) else {
                continue;
            };

            cache
                .sets
                .entry(base)
                .or_default()
                .frames
                .entry(num1)
                .or_default()
                .insert(num2, path);
        }

        cache
    }

    fn texture_for(
        &mut self,
        ctx: &egui::Context,
        base: &str,
        _turn: usize,
        animation_time: f64,
    ) -> Option<TextureHandle> {
        let path = {
            let set = self.sets.get(base)?;
            set.path_for(animation_time)?
        };

        if let Some(texture) = self.textures.get(&path) {
            return Some(texture.clone());
        }

        let texture = load_sprite_texture(ctx, &path)?;
        self.textures.insert(path, texture.clone());
        Some(texture)
    }
}

fn parse_sprite_name(path: &Path) -> Option<(String, u32, u32)> {
    let stem = path.file_stem()?.to_str()?;
    let (left, num2) = stem.rsplit_once('_')?;
    let (base, num1) = left.rsplit_once('_')?;
    Some((base.to_string(), num1.parse().ok()?, num2.parse().ok()?))
}

fn load_sprite_texture(ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
    let image = image::open(path).ok()?.to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let color_image = ColorImage::from_rgba_unmultiplied(size, image.as_raw());

    Some(ctx.load_texture(
        format!("sprite:{}", path.display()),
        color_image,
        TextureOptions::NEAREST,
    ))
}

fn sprite_rect_for(rect: Rect, texture_size: Vec2) -> Rect {
    let max_size = rect.size() * 0.94;
    let scale = (max_size.x / texture_size.x).min(max_size.y / texture_size.y);
    Rect::from_center_size(rect.center(), texture_size * scale)
}

fn sprite_base_for_object(object: BoardObject, table: &ObjectTable) -> String {
    table
        .name(object.id)
        .map(sprite_base_for_name)
        .unwrap_or_else(|| String::from("missing"))
}

fn sprite_base_for_name(name: &str) -> String {
    if name == "Lava" {
        return String::from("water");
    }

    let mut result = String::new();

    for (index, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if index > 0 && !result.ends_with('_') {
                result.push('_');
            }
            result.push(ch.to_ascii_lowercase());
        } else if ch == '-' || ch == ' ' {
            result.push('_');
        } else {
            result.push(ch.to_ascii_lowercase());
        }
    }

    result
}

#[derive(Debug, Clone)]
struct ObjectVisual {
    label: String,
    color: Color32,
    italic: bool,
    white_backing: bool,
}

fn object_alpha(object: BoardObject, table: &ObjectTable, active_text_cell: bool) -> u8 {
    if table.is_text_object(object.id) && !active_text_cell {
        128
    } else {
        255
    }
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

fn sprite_tint_for_object(
    object: BoardObject,
    table: &ObjectTable,
    name: &str,
    alpha: u8,
) -> Color32 {
    if table.is_text_object(object.id) {
        let color = table
            .stripped_text_atom(object.id)
            .map(|atom| text_word_color(atom, table.inherent_text_word(object.id), table))
            .unwrap_or(Color32::WHITE);

        with_alpha(color, alpha)
    } else {
        with_alpha(object_color(name), alpha)
    }
}

fn object_visual(object: BoardObject, table: &mut ObjectTable) -> ObjectVisual {
    if let Some(atom) = table.stripped_text_atom(object.id).map(str::to_string) {
        let word = table.inherent_text_word_or_insert(object.id);
        let white_backing = matches!(word, Some(Word::Property(_)));
        let color = text_word_color(&atom, word, table);

        return ObjectVisual {
            label: atom,
            color,
            italic: false,
            white_backing,
        };
    }

    let name = table.name(object.id).unwrap_or("<missing>");
    let label = match object.direction {
        Direction::Right => name.to_string(),
        direction => format!("{}{name}", direction_marker(direction)),
    };

    ObjectVisual {
        label,
        color: object_color(name),
        italic: true,
        white_backing: false,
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

fn object_color(name: &str) -> Color32 {
    match name {
        "Baba" => Color32::from_rgb(245, 245, 245),
        "Belt" => Color32::from_rgb(65, 145, 235),
        "Cliff" => Color32::from_rgb(82, 50, 32),
        "Wall" => Color32::from_rgb(118, 138, 158),
        "Box" => Color32::from_rgb(205, 154, 95),
        "Cursor" => Color32::from_rgb(255, 120, 202),
        "Flag" => Color32::from_rgb(255, 218, 72),
        "Level" => Color32::from_rgb(28, 52, 87),
        "Line" => Color32::from_rgb(74, 112, 185),
        "Rock" => Color32::from_rgb(158, 155, 145),
        "Water" => Color32::from_rgb(92, 176, 238),
        "Lava" => Color32::from_rgb(230, 70, 52),
        "Skull" => Color32::from_rgb(235, 85, 95),
        "Door" => Color32::from_rgb(190, 130, 72),
        "Ice" => Color32::from_rgb(150, 220, 250),
        _ if name.starts_with("level") => level_fill_color(),
        _ => Color32::from_rgb(180, 220, 205),
    }
}

fn text_word_color(atom: &str, word: Option<Word>, table: &ObjectTable) -> Color32 {
    match atom {
        "Baba" => Color32::from_rgb(255, 120, 202),
        "Cursor" => Color32::from_rgb(255, 218, 72),
        _ => match word {
            Some(Word::Noun(noun)) => noun_color(noun, table),
            Some(Word::Property(property)) => property_color(property),
            Some(Word::Predicate(_))
            | Some(Word::ConditionPredicate(_))
            | Some(Word::Connector(_))
            | Some(Word::Modifier(_)) => Color32::WHITE,
            None => Color32::WHITE,
        },
    }
}

fn noun_color(noun: Noun, table: &ObjectTable) -> Color32 {
    match noun {
        Noun::Object(id) => table.name(id).map(object_color).unwrap_or(Color32::WHITE),
        Noun::Class(ObjectClass::Text) => Color32::WHITE,
        Noun::Class(ObjectClass::All) => Color32::WHITE,
        Noun::Class(ObjectClass::Empty) => Color32::from_gray(210),
    }
}

fn property_color(property: Property) -> Color32 {
    match property {
        Property::Shift => Color32::from_rgb(65, 145, 235),
        Property::You => Color32::from_rgb(255, 120, 202),
        Property::Push => Color32::from_rgb(205, 154, 95),
        Property::Tele => Color32::from_rgb(92, 205, 255),
        Property::Select => Color32::from_rgb(255, 218, 72),
        Property::Win => Color32::from_rgb(255, 218, 72),
        Property::Stop => Color32::from_rgb(65, 80, 98),
        Property::Move => Color32::from_rgb(95, 220, 135),
        Property::Sink => Color32::from_rgb(52, 120, 210),
        Property::Defeat => Color32::from_rgb(220, 70, 82),
        Property::Open => Color32::from_rgb(80, 205, 230),
        Property::Shut => Color32::from_rgb(170, 110, 60),
        Property::Swap => Color32::from_rgb(190, 110, 220),
        Property::Float => Color32::from_rgb(95, 210, 235),
        Property::Word => Color32::from_rgb(225, 225, 235),
        Property::Path => Color32::from_rgb(90, 140, 220),
        Property::Level => level_fill_color(),
    }
}

fn level_fill_color() -> Color32 {
    Color32::from_rgb(20, 43, 78)
}

#[cfg(test)]
mod tests {
    use super::*;
    use baba_is_rust::object::ObjectId;

    #[test]
    fn animation_origins_follow_object_instances_before_nearest_fallback() {
        let wall = ObjectId(7);
        let first = BoardObject::new(wall);
        let second = BoardObject::new(wall);
        let mut from = Board::new(2, 1);
        let mut to = Board::new(2, 1);

        from.add_object(0, 0, first);
        from.add_object(1, 0, second);
        to.add_object(0, 0, second);
        to.add_object(1, 0, first);

        let origins = animation_origins(&from, &to);

        assert_eq!(
            origins.get(&ObjectOccurrenceKey {
                x: 0,
                y: 0,
                index: 0
            }),
            Some(&(1, 0))
        );
        assert_eq!(
            origins.get(&ObjectOccurrenceKey {
                x: 1,
                y: 0,
                index: 0
            }),
            Some(&(0, 0))
        );
    }

    #[test]
    fn lava_uses_water_sprite_with_lava_tint() {
        assert_eq!(sprite_base_for_name("Lava"), "water");
        assert_ne!(object_color("Lava"), object_color("Water"));
        assert_eq!(sprite_base_for_name("text_Lava"), "text_lava");
    }
}
