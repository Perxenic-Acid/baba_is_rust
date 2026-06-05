use std::collections::{BTreeSet, HashMap, VecDeque};
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as IoWrite};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rayon::prelude::*;
use serde::{Serialize, ser::SerializeStruct};

use crate::board::{Board, BoardObject, Direction};
use crate::grammar::derive_rules;
use crate::level_manager::LevelManager;
use crate::object::{
    Complement, Noun, ObjectClass, ObjectId, ObjectTable, Predicate, Property, Rule, RuleCondition,
    Rules, default_object_table,
};
use crate::simulation::{ControlInput, TurnStatus, step_branches_with_level_entries};

const EXPORT_DIR: &str = "exports";
const DEFAULT_MAX_NODES: usize = 20_000;
const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone)]
pub struct StateSpaceFiles {
    pub json: PathBuf,
    pub dot: PathBuf,
    pub gexf: PathBuf,
    pub graphml: PathBuf,
    pub nodes_csv: PathBuf,
    pub edges_csv: PathBuf,
    pub html: PathBuf,
    pub node_count: usize,
    pub edge_count: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
struct ExplorerState {
    level_index: usize,
    board: Board,
    turn: usize,
    won: bool,
    parent_stack: Vec<usize>,
    level_entry_icons: Vec<Vec<ObjectId>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum NodeStatus {
    Continue,
    Lost,
    Won,
}

impl NodeStatus {
    fn fill(self) -> &'static str {
        match self {
            Self::Continue => "#d9d9d9",
            Self::Lost => "#e55353",
            Self::Won => "#4d8dff",
        }
    }

    fn stroke(self) -> &'static str {
        match self {
            Self::Continue => "#3c3c3c",
            Self::Lost => "#8e1e1e",
            Self::Won => "#1e4e91",
        }
    }

    fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Continue => (217, 217, 217),
            Self::Lost => (229, 83, 83),
            Self::Won => (77, 141, 255),
        }
    }
}

#[derive(Debug, Clone)]
struct StateRecord {
    state: ExplorerState,
    export: ExportNode,
}

#[derive(Debug, Clone, Copy)]
struct ProgressCounts {
    nodes: usize,
    edges: usize,
    queue: usize,
    expanded: usize,
}

#[derive(Debug)]
struct StateSpaceProgress {
    started: Instant,
    last: Instant,
    last_nodes: usize,
    last_expanded: usize,
    max_nodes: usize,
}

impl StateSpaceProgress {
    fn new(max_nodes: usize) -> Self {
        let now = Instant::now();
        eprintln!(
            "[state-space] starting max_nodes={max_nodes} threads={}",
            rayon::current_num_threads()
        );
        if cfg!(debug_assertions) {
            eprintln!(
                "[state-space] warning: running in debug profile; large exports should use `cargo run --release -- --state-space --state-space-max=...`"
            );
        }
        let _ = io::stderr().flush();

        Self {
            started: now,
            last: now,
            last_nodes: 0,
            last_expanded: 0,
            max_nodes,
        }
    }

    fn tick(&mut self, phase: &str, counts: ProgressCounts) {
        let now = Instant::now();
        let interval = now.duration_since(self.last);
        if interval < PROGRESS_INTERVAL {
            return;
        }

        let elapsed = now.duration_since(self.started);
        let seconds = interval.as_secs_f64().max(0.001);
        let node_rate = counts.nodes.saturating_sub(self.last_nodes) as f64 / seconds;
        let expanded_rate = counts.expanded.saturating_sub(self.last_expanded) as f64 / seconds;
        let pct = if self.max_nodes == 0 {
            100.0
        } else {
            (counts.nodes as f64 / self.max_nodes as f64 * 100.0).min(100.0)
        };

        eprintln!(
            "[state-space] phase={phase} elapsed={} nodes={}/{} ({pct:.1}%) edges={} expanded={} queue={} rate={node_rate:.1} nodes/s {expanded_rate:.1} expanded/s",
            format_duration(elapsed),
            counts.nodes,
            self.max_nodes,
            counts.edges,
            counts.expanded,
            counts.queue,
        );
        let _ = io::stderr().flush();

        self.last = now;
        self.last_nodes = counts.nodes;
        self.last_expanded = counts.expanded;
    }

    fn event(&mut self, phase: &str, counts: ProgressCounts) {
        let elapsed = self.started.elapsed();
        eprintln!(
            "[state-space] phase={phase} elapsed={} nodes={} edges={} expanded={} queue={}",
            format_duration(elapsed),
            counts.nodes,
            counts.edges,
            counts.expanded,
            counts.queue,
        );
        let _ = io::stderr().flush();

        let now = Instant::now();
        self.last = now;
        self.last_nodes = counts.nodes;
        self.last_expanded = counts.expanded;
    }
}

#[derive(Debug, Clone)]
struct StateDescriptor {
    key: String,
    status: NodeStatus,
}

#[derive(Debug, Serialize)]
struct ExportGraph {
    meta: ExportMeta,
    nodes: Vec<ExportNode>,
    edges: Vec<ExportEdge>,
}

#[derive(Debug, Serialize)]
struct ExportMeta {
    start_level: String,
    levels: Vec<String>,
    equivalence: String,
    actions: Vec<String>,
    node_count: usize,
    edge_count: usize,
    truncated: bool,
    max_nodes: usize,
}

#[derive(Debug, Clone)]
struct ExportNode {
    id: String,
    index: usize,
    level: String,
    status: NodeStatus,
    depth: usize,
    operation_sequence: String,
}

impl Serialize for ExportNode {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let mut state = serializer.serialize_struct("ExportNode", 4)?;
        state.serialize_field("id", &self.id)?;
        state.serialize_field("index", &self.index)?;
        state.serialize_field("status", &node_status_label(self))?;
        state.serialize_field("operation_sequence", &self.operation_sequence)?;
        state.end()
    }
}

#[derive(Debug, Clone, Serialize)]
struct ExportEdge {
    from: String,
    to: String,
    action: String,
}

#[derive(Debug, Clone)]
struct MacroSuccessor {
    state: ExplorerState,
    sequence: String,
}

#[derive(Debug)]
struct ExpansionResult {
    from: usize,
    successors: Vec<MacroSuccessor>,
    table_changed: bool,
}

#[derive(Debug, Clone)]
struct ReachedState {
    state: ExplorerState,
    sequence: String,
    actor: Option<FoldableActor>,
    actor_key: String,
}

#[derive(Debug, Clone)]
struct PureMovementResult {
    state: ExplorerState,
    actor: FoldableActor,
    actor_key: String,
}

#[derive(Debug, Clone, Copy)]
struct FoldableActor {
    object: BoardObject,
    x: usize,
    y: usize,
}

#[derive(Debug, Clone, Copy)]
enum ExplorerAction {
    Up,
    Down,
    Left,
    Right,
    Wait,
    Confirm,
}

impl ExplorerAction {
    fn all() -> [Self; 6] {
        [
            Self::Up,
            Self::Down,
            Self::Left,
            Self::Right,
            Self::Wait,
            Self::Confirm,
        ]
    }

    fn movements() -> [Self; 4] {
        [Self::Up, Self::Down, Self::Left, Self::Right]
    }

    fn label(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
            Self::Wait => "wait",
            Self::Confirm => "enter",
        }
    }

    fn code(self) -> char {
        match self {
            Self::Up => 'u',
            Self::Down => 'd',
            Self::Left => 'l',
            Self::Right => 'r',
            Self::Wait => 'w',
            Self::Confirm => 'e',
        }
    }

    fn input(self) -> Option<ControlInput> {
        match self {
            Self::Up => Some(ControlInput::Up),
            Self::Down => Some(ControlInput::Down),
            Self::Left => Some(ControlInput::Left),
            Self::Right => Some(ControlInput::Right),
            Self::Wait => Some(ControlInput::Wait),
            Self::Confirm => None,
        }
    }
}

/// Export an abstract state-transition graph for the current `level3` example and
/// its `level1-sublevel1` child level.
pub fn export_level3_example() -> Result<StateSpaceFiles, Box<dyn Error>> {
    export_state_space(
        "level3",
        &["level3", "level1-sublevel1"],
        "state_space_level3",
        DEFAULT_MAX_NODES,
    )
}

pub fn export_state_space(
    start_level: &str,
    allowed_levels: &[&str],
    output_stem: &str,
    max_nodes: usize,
) -> Result<StateSpaceFiles, Box<dyn Error>> {
    if output_stem.contains("..") || output_stem.contains('/') || output_stem.contains('\\') {
        return Err(format!(
            "Invalid output_stem (must not contain path separators or '..'): {output_stem}"
        )
        .into());
    }

    let mut table = default_object_table();
    let manager = LevelManager::new("./maps", &mut table)?;
    let start_index = manager
        .level_index_by_name(start_level)
        .ok_or_else(|| format!("Level not found: {start_level}"))?;
    let allowed_indices = allowed_level_indices(&manager, allowed_levels)?;
    let level_entry_icons = level_entry_icons(&manager, &table);
    let board = fresh_board_for_level(&manager, &table, &level_entry_icons, start_index)
        .ok_or_else(|| format!("Could not load start level: {start_level}"))?;
    let start_state = ExplorerState {
        level_index: start_index,
        board,
        turn: 0,
        won: false,
        parent_stack: Vec::new(),
        level_entry_icons,
    };

    let mut records = Vec::new();
    let mut seen = HashMap::new();
    let mut queue = VecDeque::new();
    let mut edges = Vec::new();
    let mut edge_keys = BTreeSet::new();
    let mut expanded = BTreeSet::new();
    let mut truncated = false;
    let mut progress = StateSpaceProgress::new(max_nodes);

    intern_state(
        start_state,
        0,
        String::new(),
        &manager,
        &mut table,
        &mut records,
        &mut seen,
        &mut queue,
    );
    progress.event(
        "exploring",
        progress_counts(&records, &edges, &queue, &expanded),
    );

    while !queue.is_empty() {
        progress.tick(
            "exploring",
            progress_counts(&records, &edges, &queue, &expanded),
        );

        if records.len() >= max_nodes {
            truncated = !queue.is_empty();
            queue.clear();
            break;
        }

        let batch = pop_expansion_batch(&mut queue);
        for &from in &batch {
            expanded.insert(from);
        }

        let counts_before_expansion = progress_counts(&records, &edges, &queue, &expanded);
        let mut results = expand_batch(
            &batch,
            &records,
            &manager,
            &table,
            &allowed_indices,
            &mut progress,
            counts_before_expansion,
        );
        results.sort_by_key(|result| result.from);

        for result in results {
            let successors = if result.table_changed {
                let state = records[result.from].state.clone();
                abstract_successors(
                    state,
                    &manager,
                    &mut table,
                    &allowed_indices,
                    Some(&mut progress),
                    counts_before_expansion,
                )
            } else {
                result.successors
            };

            merge_successors(
                result.from,
                successors,
                &manager,
                &mut table,
                &mut records,
                &mut seen,
                &mut queue,
                &mut edges,
                &mut edge_keys,
                max_nodes,
                &mut truncated,
            );

            if records.len() >= max_nodes {
                queue.clear();
                break;
            }

            progress.tick(
                "exploring",
                progress_counts(&records, &edges, &queue, &expanded),
            );
        }
    }

    progress.event(
        "finalizing",
        progress_counts(&records, &edges, &queue, &expanded),
    );

    let level_names = allowed_indices
        .iter()
        .filter_map(|&index| manager.name_at(index).map(ToString::to_string))
        .collect::<Vec<_>>();
    let export_nodes = records
        .iter()
        .map(|record| record.export.clone())
        .collect::<Vec<_>>();
    let export_nodes =
        finalize_node_statuses(export_nodes, &edges, &expanded, truncated, start_level);
    let graph = ExportGraph {
        meta: ExportMeta {
            start_level: start_level.to_string(),
            levels: level_names,
            equivalence: String::from(
                "level context + parent stack + parsed rule multiset + level entry icons + positions of objects that affect movement, pushing, rules, hazards, wins, paths, and level entries; plain You/Select positions are folded by their pure walking reachability region; direction is included only for objects whose current rules make direction semantically relevant, such as Shift; Text is included because Text Is Push is inherent",
            ),
            actions: ExplorerAction::all()
                .iter()
                .map(|action| action.label().to_string())
                .collect(),
            node_count: export_nodes.len(),
            edge_count: edges.len(),
            truncated,
            max_nodes,
        },
        nodes: export_nodes,
        edges,
    };

    fs::create_dir_all(EXPORT_DIR)?;

    let json = PathBuf::from(EXPORT_DIR).join(format!("{output_stem}.json"));
    let dot = PathBuf::from(EXPORT_DIR).join(format!("{output_stem}.dot"));
    let gexf = PathBuf::from(EXPORT_DIR).join(format!("{output_stem}.gexf"));
    let graphml = PathBuf::from(EXPORT_DIR).join(format!("{output_stem}.graphml"));
    let nodes_csv = PathBuf::from(EXPORT_DIR).join(format!("{output_stem}.nodes.csv"));
    let edges_csv = PathBuf::from(EXPORT_DIR).join(format!("{output_stem}.edges.csv"));
    let html = PathBuf::from(EXPORT_DIR).join(format!("{output_stem}.html"));

    progress.event("writing json", graph_progress_counts(&graph));
    fs::write(&json, serde_json::to_string_pretty(&graph)?)?;
    progress.event("writing dot", graph_progress_counts(&graph));
    fs::write(&dot, render_dot(&graph))?;
    progress.event("writing gexf", graph_progress_counts(&graph));
    fs::write(&gexf, render_gexf(&graph))?;
    progress.event("writing graphml", graph_progress_counts(&graph));
    fs::write(&graphml, render_graphml(&graph))?;
    progress.event("writing nodes_csv", graph_progress_counts(&graph));
    fs::write(&nodes_csv, render_nodes_csv(&graph))?;
    progress.event("writing edges_csv", graph_progress_counts(&graph));
    fs::write(&edges_csv, render_edges_csv(&graph))?;
    progress.event("writing html", graph_progress_counts(&graph));
    fs::write(&html, render_html(&graph, output_stem))?;
    progress.event("done", graph_progress_counts(&graph));

    Ok(StateSpaceFiles {
        json,
        dot,
        gexf,
        graphml,
        nodes_csv,
        edges_csv,
        html,
        node_count: graph.meta.node_count,
        edge_count: graph.meta.edge_count,
        truncated,
    })
}

fn intern_state(
    state: ExplorerState,
    depth: usize,
    operation_sequence: String,
    manager: &LevelManager,
    table: &mut ObjectTable,
    records: &mut Vec<StateRecord>,
    seen: &mut HashMap<String, usize>,
    queue: &mut VecDeque<usize>,
) -> usize {
    let descriptor = describe_state(&state, manager, table);

    if let Some(&index) = seen.get(&descriptor.key) {
        return index;
    }

    let index = records.len();
    seen.insert(descriptor.key, index);
    queue.push_back(index);

    let level = manager
        .name_at(state.level_index)
        .unwrap_or("<missing>")
        .to_string();

    records.push(StateRecord {
        state,
        export: ExportNode {
            id: state_id(index),
            index,
            level,
            status: descriptor.status,
            depth,
            operation_sequence,
        },
    });

    index
}

fn progress_counts(
    records: &[StateRecord],
    edges: &[ExportEdge],
    queue: &VecDeque<usize>,
    expanded: &BTreeSet<usize>,
) -> ProgressCounts {
    ProgressCounts {
        nodes: records.len(),
        edges: edges.len(),
        queue: queue.len(),
        expanded: expanded.len(),
    }
}

fn graph_progress_counts(graph: &ExportGraph) -> ProgressCounts {
    ProgressCounts {
        nodes: graph.nodes.len(),
        edges: graph.edges.len(),
        queue: 0,
        expanded: graph.nodes.len(),
    }
}

fn pop_expansion_batch(queue: &mut VecDeque<usize>) -> Vec<usize> {
    let target = rayon::current_num_threads().max(1) * 4;
    let mut batch = Vec::with_capacity(target);

    while batch.len() < target {
        let Some(index) = queue.pop_front() else {
            break;
        };
        batch.push(index);
    }

    batch
}

fn expand_batch(
    batch: &[usize],
    records: &[StateRecord],
    manager: &LevelManager,
    table: &ObjectTable,
    allowed_indices: &BTreeSet<usize>,
    progress: &mut StateSpaceProgress,
    counts_before_expansion: ProgressCounts,
) -> Vec<ExpansionResult> {
    progress.tick("expanding-batch", counts_before_expansion);

    let table_snapshot = table.clone();
    batch
        .par_iter()
        .map(|&from| {
            let mut local_table = table_snapshot.clone();
            let len_before = local_table.len();
            let successors = abstract_successors(
                records[from].state.clone(),
                manager,
                &mut local_table,
                allowed_indices,
                None,
                counts_before_expansion,
            );
            ExpansionResult {
                from,
                successors,
                table_changed: local_table.len() != len_before,
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn merge_successors(
    from: usize,
    successors: Vec<MacroSuccessor>,
    manager: &LevelManager,
    table: &mut ObjectTable,
    records: &mut Vec<StateRecord>,
    seen: &mut HashMap<String, usize>,
    queue: &mut VecDeque<usize>,
    edges: &mut Vec<ExportEdge>,
    edge_keys: &mut BTreeSet<(usize, usize, String)>,
    max_nodes: usize,
    truncated: &mut bool,
) {
    for successor in successors {
        let next_sequence = operation_sequence_append(
            &records[from].export.operation_sequence,
            &successor.sequence,
        );
        let to = intern_state(
            successor.state,
            records[from].export.depth + 1,
            next_sequence,
            manager,
            table,
            records,
            seen,
            queue,
        );

        if edge_keys.insert((from, to, successor.sequence.clone())) {
            edges.push(ExportEdge {
                from: state_id(from),
                to: state_id(to),
                action: successor.sequence,
            });
        }

        if records.len() >= max_nodes {
            *truncated = true;
            break;
        }
    }
}

fn operation_sequence_with(prefix: &str, action: ExplorerAction) -> String {
    let mut sequence = String::with_capacity(prefix.len() + 1);
    sequence.push_str(prefix);
    sequence.push(action.code());
    sequence
}

fn operation_sequence_append(prefix: &str, suffix: &str) -> String {
    let mut sequence = String::with_capacity(prefix.len() + suffix.len());
    sequence.push_str(prefix);
    sequence.push_str(suffix);
    sequence
}

fn finalize_node_statuses(
    mut nodes: Vec<ExportNode>,
    edges: &[ExportEdge],
    expanded: &BTreeSet<usize>,
    truncated: bool,
    target_win_level: &str,
) -> Vec<ExportNode> {
    if !truncated {
        mark_no_win_deadlocks(&mut nodes, edges, target_win_level);
        return nodes;
    }

    for node in &mut nodes {
        if node.status == NodeStatus::Won || !expanded.contains(&node.index) {
            continue;
        }

        let has_non_self_edge = edges
            .iter()
            .any(|edge| edge.from == node.id && edge.to != node.id);

        if !has_non_self_edge {
            node.status = NodeStatus::Lost;
        }
    }

    nodes
}

fn mark_no_win_deadlocks(nodes: &mut [ExportNode], edges: &[ExportEdge], target_win_level: &str) {
    let id_to_index = nodes
        .iter()
        .map(|node| (node.id.clone(), node.index))
        .collect::<HashMap<_, _>>();
    let mut reverse_edges = vec![Vec::new(); nodes.len()];

    for edge in edges {
        let Some(&from) = id_to_index.get(&edge.from) else {
            continue;
        };
        let Some(&to) = id_to_index.get(&edge.to) else {
            continue;
        };

        reverse_edges[to].push(from);
    }

    let mut can_reach_win = BTreeSet::new();
    let mut queue = VecDeque::new();

    for node in nodes.iter() {
        if node.status == NodeStatus::Won
            && node.level == target_win_level
            && can_reach_win.insert(node.index)
        {
            queue.push_back(node.index);
        }
    }

    while let Some(index) = queue.pop_front() {
        for &previous in &reverse_edges[index] {
            if can_reach_win.insert(previous) {
                queue.push_back(previous);
            }
        }
    }

    for node in nodes {
        if node.status != NodeStatus::Won && !can_reach_win.contains(&node.index) {
            node.status = NodeStatus::Lost;
        }
    }
}

fn abstract_successors(
    state: ExplorerState,
    manager: &LevelManager,
    table: &mut ObjectTable,
    allowed_indices: &BTreeSet<usize>,
    mut progress: Option<&mut StateSpaceProgress>,
    progress_counts: ProgressCounts,
) -> Vec<MacroSuccessor> {
    let from_key = describe_state(&state, manager, table).key;
    let start_invariant = movement_invariant_key(&state, manager, table);
    let start_rules = derive_rules(&state.board, table);
    let level_entry_ids = state.level_entry_ids().into_iter().collect::<BTreeSet<_>>();
    tick_progress(&mut progress, "expanding", progress_counts);
    let closure = pure_movement_closure(&state, manager, table, &mut progress, progress_counts);
    let mut successors_by_key = HashMap::<String, MacroSuccessor>::new();

    for reached in closure {
        tick_progress(&mut progress, "expanding", progress_counts);

        let reached_key = format!("{start_invariant};actors={}", reached.actor_key);

        for action in ExplorerAction::all() {
            let segment = operation_sequence_with(&reached.sequence, action);

            if action.input().is_some_and(|input| {
                pure_movement_step_with_rules(
                    &reached.state,
                    table,
                    &start_rules,
                    &level_entry_ids,
                    reached.actor,
                    input,
                )
                .is_some()
            }) {
                continue;
            }

            if action.input().is_some_and(|input| {
                !movement_may_have_effect(
                    &reached.state,
                    table,
                    &start_rules,
                    &level_entry_ids,
                    reached.actor,
                    input,
                )
            }) {
                continue;
            }

            if matches!(action, ExplorerAction::Confirm)
                && !confirm_may_have_effect(
                    &reached.state,
                    manager,
                    table,
                    allowed_indices,
                    &start_rules,
                    reached.actor,
                )
            {
                continue;
            }

            for next in apply_action(
                reached.state.clone(),
                action,
                manager,
                table,
                allowed_indices,
            ) {
                if action.input().is_some()
                    && !next.won
                    && movement_invariant_key(&next, manager, table) == start_invariant
                {
                    continue;
                }

                let descriptor = describe_state(&next, manager, table);
                if descriptor.key == from_key || descriptor.key == reached_key {
                    continue;
                }

                let successor = MacroSuccessor {
                    state: next,
                    sequence: segment.clone(),
                };

                match successors_by_key.get_mut(&descriptor.key) {
                    Some(existing) if existing.sequence.len() <= successor.sequence.len() => {}
                    Some(existing) => *existing = successor,
                    None => {
                        successors_by_key.insert(descriptor.key, successor);
                    }
                }
            }
        }
    }

    successors_by_key.into_values().collect()
}

fn tick_progress(
    progress: &mut Option<&mut StateSpaceProgress>,
    phase: &str,
    counts: ProgressCounts,
) {
    if let Some(progress) = progress.as_deref_mut() {
        progress.tick(phase, counts);
    }
}

fn pure_movement_step_with_rules(
    state: &ExplorerState,
    table: &ObjectTable,
    rules: &Rules,
    level_entry_ids: &BTreeSet<ObjectId>,
    actor: Option<FoldableActor>,
    input: ControlInput,
) -> Option<PureMovementResult> {
    let direction = control_direction(input)?;
    let FoldableActor {
        mut object,
        mut x,
        mut y,
    } = actor?;

    let has_you = rules.object_has_property_at(&state.board, table, object.id, x, y, Property::You);
    let has_select =
        rules.object_has_property_at(&state.board, table, object.id, x, y, Property::Select);
    let mut next = state.clone();
    let mut moved = false;

    if has_you
        && let Some((to_x, to_y)) = pure_you_destination(&next.board, table, rules, x, y, direction)
    {
        move_foldable_actor(
            &mut next.board,
            &mut object,
            &mut x,
            &mut y,
            to_x,
            to_y,
            direction,
        )?;
        moved = true;
    }

    if has_select
        && let Some((to_x, to_y)) = pure_select_destination(
            &next.board,
            table,
            rules,
            object.id,
            x,
            y,
            direction,
            level_entry_ids,
        )
    {
        move_foldable_actor(
            &mut next.board,
            &mut object,
            &mut x,
            &mut y,
            to_x,
            to_y,
            direction,
        )?;
        moved = true;
    }

    if !moved {
        return None;
    }

    next.board.canonicalize();
    next.turn = next.turn.saturating_add(1);
    let actor = FoldableActor { object, x, y };
    Some(PureMovementResult {
        state: next,
        actor,
        actor_key: foldable_actor_key(table, object.id, x, y),
    })
}

fn movement_may_have_effect(
    state: &ExplorerState,
    table: &ObjectTable,
    rules: &Rules,
    level_entry_ids: &BTreeSet<ObjectId>,
    actor: Option<FoldableActor>,
    input: ControlInput,
) -> bool {
    let Some(direction) = control_direction(input) else {
        return true;
    };
    let Some(FoldableActor { object, x, y }) = actor else {
        return true;
    };

    let has_you = rules.object_has_property_at(&state.board, table, object.id, x, y, Property::You);
    let has_select =
        rules.object_has_property_at(&state.board, table, object.id, x, y, Property::Select);

    if has_you
        && let Some((to_x, to_y)) = destination(&state.board, x, y, direction)
        && movement_destination_may_have_effect(&state.board, table, rules, to_x, to_y)
    {
        return true;
    }

    if has_select
        && let Some((to_x, to_y)) = destination(&state.board, x, y, direction)
        && select_destination_may_have_effect(
            &state.board,
            table,
            rules,
            object.id,
            to_x,
            to_y,
            level_entry_ids,
        )
    {
        return true;
    }

    false
}

fn movement_destination_may_have_effect(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    x: usize,
    y: usize,
) -> bool {
    let Some(cell) = board.get(x, y) else {
        return false;
    };

    if cell.objects.is_empty() {
        return rules.empty_has_property(Property::Win)
            || rules.empty_has_property(Property::Sink)
            || rules.empty_has_property(Property::Defeat);
    }

    cell.objects.iter().any(|object| {
        pure_overlap_is_eventful(board, table, rules, object.id, x, y)
            || rules.object_has_property_at(board, table, object.id, x, y, Property::Push)
    })
}

fn select_destination_may_have_effect(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    actor_id: ObjectId,
    x: usize,
    y: usize,
    _level_entry_ids: &BTreeSet<ObjectId>,
) -> bool {
    let Some(cell) = board.get(x, y) else {
        return false;
    };

    let is_level_entry = cell
        .objects
        .iter()
        .any(|object| object.level_entry.is_some());
    let is_path = cell
        .objects
        .iter()
        .any(|object| rules.object_has_property_at(board, table, object.id, x, y, Property::Path));

    (is_level_entry || is_path)
        && cell.objects.iter().any(|object| {
            object.id != actor_id && pure_overlap_is_eventful(board, table, rules, object.id, x, y)
        })
}

fn confirm_may_have_effect(
    state: &ExplorerState,
    manager: &LevelManager,
    table: &mut ObjectTable,
    allowed_indices: &BTreeSet<usize>,
    rules: &Rules,
    actor: Option<FoldableActor>,
) -> bool {
    if state.won {
        return !state.parent_stack.is_empty();
    }

    selected_level_index_at_actor(state, manager, table, allowed_indices, rules, actor).is_some()
}

fn selected_level_index_at_actor(
    state: &ExplorerState,
    manager: &LevelManager,
    table: &ObjectTable,
    allowed_indices: &BTreeSet<usize>,
    rules: &Rules,
    actor: Option<FoldableActor>,
) -> Option<usize> {
    let FoldableActor { object, x, y } = actor?;

    if !rules.object_has_property_at(&state.board, table, object.id, x, y, Property::Select) {
        return None;
    }

    let cell = state.board.get(x, y)?;
    for object in &cell.objects {
        if rules.object_has_property_at(&state.board, table, object.id, x, y, Property::Select) {
            continue;
        }

        let index = object.level_entry.or_else(|| {
            table
                .name(object.id)
                .and_then(|name| manager.level_index_by_name(name))
        });

        if let Some(index) = index
            && index != state.level_index
            && allowed_indices.contains(&index)
        {
            return Some(index);
        }
    }

    None
}

fn foldable_actor_instances(
    state: &ExplorerState,
    table: &ObjectTable,
    rules: &Rules,
    level_entry_ids: &BTreeSet<ObjectId>,
) -> Vec<(BoardObject, usize, usize)> {
    let mut actors = Vec::new();

    for y in 0..state.board.height {
        for x in 0..state.board.width {
            let Some(cell) = state.board.get(x, y) else {
                continue;
            };

            for &object in &cell.objects {
                if foldable_actor_object(&state.board, table, rules, object, x, y, level_entry_ids)
                {
                    actors.push((object, x, y));
                }
            }
        }
    }

    actors
}

fn foldable_actor_key(table: &ObjectTable, id: ObjectId, x: usize, y: usize) -> String {
    format!(
        "{}:{x}:{y}",
        display_object_name(table.name(id).unwrap_or("<missing>"))
    )
}

fn move_foldable_actor(
    board: &mut Board,
    object: &mut BoardObject,
    x: &mut usize,
    y: &mut usize,
    to_x: usize,
    to_y: usize,
    direction: Direction,
) -> Option<()> {
    board.take_object(*x, *y, *object)?;
    object.direction = direction;
    board.add_object(to_x, to_y, *object);
    *x = to_x;
    *y = to_y;
    Some(())
}

fn pure_you_destination(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    x: usize,
    y: usize,
    direction: Direction,
) -> Option<(usize, usize)> {
    let (to_x, to_y) = destination(board, x, y, direction)?;

    if rules.empty_has_property(Property::Stop) && board.get(to_x, to_y)?.objects.is_empty() {
        return None;
    }

    let cell = board.get(to_x, to_y)?;
    if cell.objects.iter().any(|object| {
        pure_overlap_is_eventful(board, table, rules, object.id, to_x, to_y)
            || rules.object_has_property_at(board, table, object.id, to_x, to_y, Property::Stop)
            || rules.object_has_property_at(board, table, object.id, to_x, to_y, Property::Push)
    }) {
        return None;
    }

    Some((to_x, to_y))
}

fn pure_select_destination(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    actor_id: ObjectId,
    x: usize,
    y: usize,
    direction: Direction,
    _level_entry_ids: &BTreeSet<ObjectId>,
) -> Option<(usize, usize)> {
    let (to_x, to_y) = destination(board, x, y, direction)?;
    let cell = board.get(to_x, to_y)?;

    if cell.objects.iter().any(|object| {
        object.id != actor_id
            && pure_overlap_is_eventful(board, table, rules, object.id, to_x, to_y)
    }) {
        return None;
    }

    let is_level_entry = cell
        .objects
        .iter()
        .any(|object| object.level_entry.is_some());
    let is_path = cell.objects.iter().any(|object| {
        rules.object_has_property_at(board, table, object.id, to_x, to_y, Property::Path)
    });

    (is_level_entry || is_path).then_some((to_x, to_y))
}

fn pure_overlap_is_eventful(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    id: ObjectId,
    x: usize,
    y: usize,
) -> bool {
    [
        Property::Win,
        Property::Sink,
        Property::Defeat,
        Property::Open,
        Property::Shut,
        Property::Swap,
        Property::Tele,
        Property::Float,
    ]
    .iter()
    .any(|&property| rules.object_has_property_at(board, table, id, x, y, property))
}

fn destination(board: &Board, x: usize, y: usize, direction: Direction) -> Option<(usize, usize)> {
    let (dx, dy) = direction.delta();
    let to_x = x.checked_add_signed(dx)?;
    let to_y = y.checked_add_signed(dy)?;

    board.index(to_x, to_y).map(|_| (to_x, to_y))
}

fn control_direction(input: ControlInput) -> Option<Direction> {
    match input {
        ControlInput::Up => Some(Direction::Up),
        ControlInput::Down => Some(Direction::Down),
        ControlInput::Left => Some(Direction::Left),
        ControlInput::Right => Some(Direction::Right),
        ControlInput::Wait => None,
    }
}

fn pure_movement_closure(
    state: &ExplorerState,
    manager: &LevelManager,
    table: &mut ObjectTable,
    progress: &mut Option<&mut StateSpaceProgress>,
    progress_counts: ProgressCounts,
) -> Vec<ReachedState> {
    if state.won || state_board_has_level_win(&state.board, table) {
        return vec![ReachedState {
            state: state.clone(),
            sequence: String::new(),
            actor: None,
            actor_key: String::new(),
        }];
    }

    let rules = derive_rules(&state.board, table);
    let level_entry_ids = state.level_entry_ids().into_iter().collect::<BTreeSet<_>>();
    let start_won = state.won || rules_level_is_win(table, &rules);
    let start_invariant =
        movement_invariant_key_with_rules(state, manager, table, &rules, start_won);
    let start_actors = foldable_actor_instances(state, table, &rules, &level_entry_ids);
    let &[(object, x, y)] = start_actors.as_slice() else {
        return vec![ReachedState {
            state: state.clone(),
            sequence: String::new(),
            actor: None,
            actor_key: String::new(),
        }];
    };
    let start_actor = FoldableActor { object, x, y };
    let start_actor_key = foldable_actor_key(table, object.id, x, y);

    let mut closure = Vec::new();
    let mut queue = VecDeque::new();
    let mut seen = BTreeSet::new();

    seen.insert(start_actor_key.clone());
    queue.push_back(ReachedState {
        state: state.clone(),
        sequence: String::new(),
        actor: Some(start_actor),
        actor_key: start_actor_key,
    });

    while let Some(reached) = queue.pop_front() {
        tick_progress(progress, "walking-closure", progress_counts);
        closure.push(reached.clone());

        for action in ExplorerAction::movements() {
            let Some(input) = action.input() else {
                continue;
            };

            let Some(next) = pure_movement_step_with_rules(
                &reached.state,
                table,
                &rules,
                &level_entry_ids,
                reached.actor,
                input,
            ) else {
                continue;
            };

            debug_assert_eq!(
                movement_invariant_key(&next.state, manager, table),
                start_invariant
            );

            if !seen.insert(next.actor_key.clone()) {
                continue;
            }

            queue.push_back(ReachedState {
                state: next.state,
                sequence: operation_sequence_with(&reached.sequence, action),
                actor: Some(next.actor),
                actor_key: next.actor_key,
            });
        }
    }

    closure
}

fn apply_action(
    mut state: ExplorerState,
    action: ExplorerAction,
    manager: &LevelManager,
    table: &mut ObjectTable,
    allowed_indices: &BTreeSet<usize>,
) -> Vec<ExplorerState> {
    if !state.won && state_board_has_level_win(&state.board, table) {
        state.won = true;
    }

    if let Some(input) = action.input() {
        if state.won {
            return vec![state];
        }

        return apply_input_action(state, input, manager, table);
    }

    if state.won {
        exit_to_parent(&mut state, manager, table);
        return vec![state];
    }

    if let Some(child) = selected_level_index(&mut state, manager, table, allowed_indices) {
        enter_level_index(&mut state, child, manager, table);
    }

    vec![state]
}

fn apply_input_action(
    state: ExplorerState,
    input: ControlInput,
    manager: &LevelManager,
    table: &mut ObjectTable,
) -> Vec<ExplorerState> {
    let level_entry_ids = state.level_entry_ids();
    step_branches_with_level_entries(&state.board, table, input, &level_entry_ids)
        .into_iter()
        .map(|result| {
            let mut next = state.clone();
            next.board = result.board;
            next.turn = next.turn.saturating_add(1);
            next.won = result.status == TurnStatus::Won;

            if !next.won {
                apply_level_transformation(&mut next, manager, table);
            }

            next
        })
        .collect()
}

fn describe_state(
    state: &ExplorerState,
    manager: &LevelManager,
    table: &mut ObjectTable,
) -> StateDescriptor {
    let rules = derive_rules(&state.board, table);
    let state_won = state.won || rules_level_is_win(table, &rules);
    let status = if state_won {
        NodeStatus::Won
    } else if has_actor(&state.board, table, &rules) {
        NodeStatus::Continue
    } else {
        NodeStatus::Lost
    };

    let invariant = movement_invariant_key_with_rules(state, manager, table, &rules, state_won);
    let actor_key = if state_won {
        String::from("won")
    } else {
        foldable_actor_positions_state_key(state, table)
    };
    let key = format!("{invariant};actors={actor_key}");

    StateDescriptor { key, status }
}

fn movement_invariant_key(
    state: &ExplorerState,
    manager: &LevelManager,
    table: &mut ObjectTable,
) -> String {
    let rules = derive_rules(&state.board, table);
    let state_won = state.won || rules_level_is_win(table, &rules);
    movement_invariant_key_with_rules(state, manager, table, &rules, state_won)
}

fn movement_invariant_key_with_rules(
    state: &ExplorerState,
    manager: &LevelManager,
    table: &ObjectTable,
    rules: &Rules,
    state_won: bool,
) -> String {
    let rules_key = rule_lines(rules, table);
    let push_key = push_feasibility_key(state, table, rules);
    let parent_stack = state
        .parent_stack
        .iter()
        .filter_map(|&index| manager.name_at(index))
        .collect::<Vec<_>>()
        .join("/");
    let level = manager.name_at(state.level_index).unwrap_or("<missing>");
    let entry_icon_key = level_entry_icon_key(&state.level_entry_icons, table);
    format!(
        "level={level};parents={parent_stack};won={};rules={};entries={entry_icon_key};push={push_key}",
        state_won,
        rules_key.join(" || ")
    )
}

fn state_board_has_level_win(board: &Board, table: &mut ObjectTable) -> bool {
    let rules = derive_rules(board, table);
    rules_level_is_win(table, &rules)
}

fn rules_level_is_win(table: &ObjectTable, rules: &Rules) -> bool {
    table
        .id_of("Level")
        .is_some_and(|level| rules.object_has_property(table, level, Property::Win))
}

fn push_feasibility_key(state: &ExplorerState, table: &ObjectTable, rules: &Rules) -> String {
    let mut parts = Vec::new();
    let level_entry_ids = state.level_entry_ids().into_iter().collect::<BTreeSet<_>>();

    parts.push(format!("size={}x{}", state.board.width, state.board.height));

    for y in 0..state.board.height {
        for x in 0..state.board.width {
            let Some(cell) = state.board.get(x, y) else {
                continue;
            };

            for object in &cell.objects {
                if object_affects_push_feasibility(
                    &state.board,
                    table,
                    rules,
                    *object,
                    x,
                    y,
                    &level_entry_ids,
                ) {
                    let direction =
                        transition_relevant_direction(&state.board, table, rules, object, x, y);
                    parts.push(format!(
                        "{}:{x}:{y}:{}",
                        display_object_name(table.name(object.id).unwrap_or("<missing>")),
                        direction
                    ));
                }
            }
        }
    }

    if rules.empty_has_property(Property::Stop) {
        parts.push(String::from("empty:Stop"));
    }
    if rules.empty_has_property(Property::Path) {
        parts.push(String::from("empty:Path"));
    }
    if rules.empty_has_property(Property::You) {
        parts.push(String::from("empty:You"));
    }
    if rules.empty_has_property(Property::Win) {
        parts.push(String::from("empty:Win"));
    }

    parts.join("|")
}

fn foldable_actor_positions_state_key(state: &ExplorerState, table: &mut ObjectTable) -> String {
    let rules = derive_rules(&state.board, table);
    let level_entry_ids = state.level_entry_ids().into_iter().collect::<BTreeSet<_>>();
    foldable_actor_positions_state_key_with_rules(state, table, &rules, &level_entry_ids)
}

fn foldable_actor_positions_state_key_with_rules(
    state: &ExplorerState,
    table: &ObjectTable,
    rules: &Rules,
    level_entry_ids: &BTreeSet<ObjectId>,
) -> String {
    let mut parts = Vec::new();

    for y in 0..state.board.height {
        for x in 0..state.board.width {
            let Some(cell) = state.board.get(x, y) else {
                continue;
            };

            for object in &cell.objects {
                if foldable_actor_object(&state.board, table, rules, *object, x, y, level_entry_ids)
                {
                    parts.push(format!(
                        "{}:{x}:{y}",
                        display_object_name(table.name(object.id).unwrap_or("<missing>"))
                    ));
                }
            }
        }
    }

    parts.sort();
    parts.join("|")
}

fn transition_relevant_direction(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    object: &BoardObject,
    x: usize,
    y: usize,
) -> &'static str {
    if rules.object_has_property_at(board, table, object.id, x, y, Property::Shift) {
        display_direction(object.direction)
    } else if rules.object_has_property_at(board, table, object.id, x, y, Property::Move) {
        display_direction(object.direction)
    } else if rules.iter().any(|rule| {
        rule.subject_matches_object(table, object.id)
            && rule
                .conditions
                .iter()
                .any(|condition| matches!(condition, RuleCondition::Facing { .. }))
    }) {
        display_direction(object.direction)
    } else {
        "-"
    }
}

fn object_affects_push_feasibility(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    object: BoardObject,
    x: usize,
    y: usize,
    level_entry_ids: &BTreeSet<ObjectId>,
) -> bool {
    if foldable_actor_object(board, table, rules, object, x, y, level_entry_ids) {
        return false;
    }

    if object.level_entry.is_some() || table.id_of("Level") == Some(object.id) {
        return true;
    }

    if table.is_text_object(object.id) {
        return true;
    }

    let relevant_properties = [
        Property::You,
        Property::Select,
        Property::Push,
        Property::Stop,
        Property::Shift,
        Property::Move,
        Property::Sink,
        Property::Defeat,
        Property::Open,
        Property::Shut,
        Property::Swap,
        Property::Tele,
        Property::Float,
        Property::Win,
        Property::Path,
        Property::Word,
        Property::Level,
    ];

    relevant_properties
        .iter()
        .any(|&property| rules.object_has_property_at(board, table, object.id, x, y, property))
}

fn foldable_actor_object(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    object: BoardObject,
    x: usize,
    y: usize,
    _level_entry_ids: &BTreeSet<ObjectId>,
) -> bool {
    let is_actor = rules.object_has_property_at(board, table, object.id, x, y, Property::You)
        || rules.object_has_property_at(board, table, object.id, x, y, Property::Select);

    if !is_actor
        || table.is_text_object(object.id)
        || object.level_entry.is_some()
        || table.id_of("Level") == Some(object.id)
    {
        return false;
    }

    actor_rules_are_foldable(board, table, rules, object.id, x, y)
}

fn actor_rules_are_foldable(
    board: &Board,
    table: &ObjectTable,
    rules: &Rules,
    id: ObjectId,
    x: usize,
    y: usize,
) -> bool {
    for rule in rules.iter() {
        if !rule_subject_could_match_object(table, &rule, id) {
            continue;
        }

        if !rule.conditions.is_empty() {
            return false;
        }

        if !rule.applies_to_object_at(Some(board), table, id, x, y) {
            continue;
        }

        if rule.predicate != Predicate::Is || rule.complement_negated {
            return false;
        }

        match rule.complement {
            Complement::Property(Property::You | Property::Select) => {}
            _ => return false,
        }
    }

    true
}

fn rule_subject_could_match_object(table: &ObjectTable, rule: &Rule, id: ObjectId) -> bool {
    match (rule.noun, rule.subject_negated) {
        (Noun::Object(target), false) => id == target,
        (Noun::Object(target), true) => state_space_all_object(table, id) && id != target,
        (Noun::Class(ObjectClass::Text), false) => table.is_text_object(id),
        (Noun::Class(ObjectClass::Text), true) => state_space_all_object(table, id),
        (Noun::Class(ObjectClass::All), false) => state_space_all_object(table, id),
        (Noun::Class(ObjectClass::All), true) => {
            table.is_text_object(id) && !state_space_level_object(table, id)
        }
        (Noun::Class(ObjectClass::Empty), false) => false,
        (Noun::Class(ObjectClass::Empty), true) => state_space_all_object(table, id),
    }
}

fn state_space_all_object(table: &ObjectTable, id: ObjectId) -> bool {
    !table.is_text_object(id) && !state_space_level_object(table, id)
}

fn state_space_level_object(table: &ObjectTable, id: ObjectId) -> bool {
    table.id_of("Level") == Some(id)
}

fn has_actor(board: &Board, table: &ObjectTable, rules: &Rules) -> bool {
    if (rules.empty_has_property(Property::You) || rules.empty_has_property(Property::Select))
        && board.cells.iter().any(|cell| cell.objects.is_empty())
    {
        return true;
    }

    for y in 0..board.height {
        for x in 0..board.width {
            let Some(cell) = board.get(x, y) else {
                continue;
            };

            if cell.objects.iter().any(|object| {
                rules.object_has_property_at(board, table, object.id, x, y, Property::You)
                    || rules.object_has_property_at(board, table, object.id, x, y, Property::Select)
            }) {
                return true;
            }
        }
    }

    false
}

fn selected_level_index(
    state: &mut ExplorerState,
    manager: &LevelManager,
    table: &mut ObjectTable,
    allowed_indices: &BTreeSet<usize>,
) -> Option<usize> {
    let rules = derive_rules(&state.board, table);
    selected_level_index_with_rules(state, manager, table, allowed_indices, &rules)
}

fn selected_level_index_with_rules(
    state: &ExplorerState,
    manager: &LevelManager,
    table: &ObjectTable,
    allowed_indices: &BTreeSet<usize>,
    rules: &Rules,
) -> Option<usize> {
    for y in 0..state.board.height {
        for x in 0..state.board.width {
            let Some(cell) = state.board.get(x, y) else {
                continue;
            };

            let has_select = cell.objects.iter().any(|object| {
                rules.object_has_property_at(&state.board, table, object.id, x, y, Property::Select)
            });

            if !has_select {
                continue;
            }

            for object in &cell.objects {
                if rules.object_has_property_at(
                    &state.board,
                    table,
                    object.id,
                    x,
                    y,
                    Property::Select,
                ) {
                    continue;
                }

                let index = object.level_entry.or_else(|| {
                    table
                        .name(object.id)
                        .and_then(|name| manager.level_index_by_name(name))
                });

                if let Some(index) = index
                    && index != state.level_index
                    && allowed_indices.contains(&index)
                {
                    return Some(index);
                }
            }
        }
    }

    None
}

fn enter_level_index(
    state: &mut ExplorerState,
    index: usize,
    manager: &LevelManager,
    table: &ObjectTable,
) -> bool {
    let parent = state.level_index;
    state.parent_stack.push(parent);

    if load_level_index(state, index, manager, table) {
        true
    } else {
        state.parent_stack.pop();
        false
    }
}

fn exit_to_parent(state: &mut ExplorerState, manager: &LevelManager, table: &ObjectTable) -> bool {
    let Some(parent) = state.parent_stack.pop() else {
        return false;
    };

    load_level_index(state, parent, manager, table)
}

fn apply_level_transformation(
    state: &mut ExplorerState,
    manager: &LevelManager,
    table: &mut ObjectTable,
) -> bool {
    let Some(parent_index) = state.parent_stack.last().copied() else {
        return false;
    };

    let current_index = state.level_index;
    let Some(targets) = level_transform_targets(state, table) else {
        return false;
    };

    state.level_entry_icons[current_index] = targets;
    state.parent_stack.pop();
    load_level_index(state, parent_index, manager, table)
}

fn level_transform_targets(
    state: &ExplorerState,
    table: &mut ObjectTable,
) -> Option<Vec<ObjectId>> {
    let rules = derive_rules(&state.board, table);
    let level = table.id_of("Level")?;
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
            Complement::Noun(Noun::Class(ObjectClass::Text)) => table.insert_text_object_for(level),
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

fn load_level_index(
    state: &mut ExplorerState,
    index: usize,
    manager: &LevelManager,
    table: &ObjectTable,
) -> bool {
    let Some(board) = fresh_board_for_level(manager, table, &state.level_entry_icons, index) else {
        return false;
    };

    state.level_index = index;
    state.board = board;
    state.turn = 0;
    state.won = false;
    true
}

fn fresh_board_for_level(
    manager: &LevelManager,
    table: &ObjectTable,
    level_entry_icons: &[Vec<ObjectId>],
    index: usize,
) -> Option<Board> {
    let mut board = manager.board_at(index)?.clone();
    apply_level_entry_icons(&mut board, table, manager, level_entry_icons);
    Some(board)
}

fn level_entry_icons(manager: &LevelManager, table: &ObjectTable) -> Vec<Vec<ObjectId>> {
    manager
        .level_names()
        .map(|name| table.id_of(name).into_iter().collect())
        .collect()
}

fn apply_level_entry_icons(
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

        cell.objects.sort_unstable();
        return true;
    }

    false
}

impl ExplorerState {
    fn level_entry_ids(&self) -> Vec<ObjectId> {
        self.level_entry_icons.iter().flatten().copied().collect()
    }
}

fn allowed_level_indices(
    manager: &LevelManager,
    allowed_levels: &[&str],
) -> Result<BTreeSet<usize>, Box<dyn Error>> {
    let mut indices = BTreeSet::new();

    for level in allowed_levels {
        let index = manager
            .level_index_by_name(level)
            .ok_or_else(|| format!("Level not found: {level}"))?;
        indices.insert(index);
    }

    Ok(indices)
}

fn level_entry_icon_key(level_entry_icons: &[Vec<ObjectId>], table: &ObjectTable) -> String {
    level_entry_icons
        .iter()
        .enumerate()
        .map(|(index, icons)| {
            let names = icons
                .iter()
                .filter_map(|&id| table.name(id))
                .map(display_object_name)
                .collect::<Vec<_>>()
                .join("+");
            format!("{index}:{names}")
        })
        .collect::<Vec<_>>()
        .join("|")
}

fn rule_lines(rules: &Rules, table: &ObjectTable) -> Vec<String> {
    rules
        .iter_with_counts()
        .map(|(rule, count)| {
            let count_suffix = if count > 1 {
                format!(" x{count}")
            } else {
                String::new()
            };
            format!("{}{}", display_rule(&rule, table), count_suffix)
        })
        .collect()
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
        Noun::Object(id) => table
            .name(id)
            .map(display_object_name)
            .unwrap_or_else(|| String::from("<missing>")),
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

fn display_direction(direction: Direction) -> &'static str {
    match direction {
        Direction::Up => "^",
        Direction::Down => "v",
        Direction::Left => "<",
        Direction::Right => ">",
    }
}

fn display_object_name(name: &str) -> String {
    let mut rest = name;
    let mut depth = 0;

    while let Some(atom) = rest.strip_prefix("text_") {
        depth += 1;
        rest = atom;
    }

    if depth == 0 {
        rest.to_string()
    } else {
        format!("{}:{rest}", "t".repeat(depth))
    }
}

fn state_id(index: usize) -> String {
    format!("S{index}")
}

fn render_dot(graph: &ExportGraph) -> String {
    let mut output = String::new();
    output.push_str("digraph state_space {\n");
    output.push_str("  graph [rankdir=LR, bgcolor=\"white\"];\n");
    output.push_str("  node [shape=circle, style=filled, fontname=\"JetBrains Mono\"];\n");
    output.push_str("  edge [fontname=\"JetBrains Mono\", color=\"#777777\"];\n");

    for node in &graph.nodes {
        let label = if node.operation_sequence.is_empty() {
            format!("{}\\n{}", node.id, node_status_label(node))
        } else {
            format!(
                "{}\\n{}\\n{}",
                node.id,
                node_status_label(node),
                node.operation_sequence
            )
        };
        let _ = writeln!(
            output,
            "  {} [label=\"{}\", fillcolor=\"{}\", color=\"{}\"];",
            node.id,
            dot_escape(&label),
            node.status.fill(),
            node.status.stroke()
        );
    }

    for edge in &graph.edges {
        let _ = writeln!(
            output,
            "  {} -> {} [label=\"{}\"];",
            edge.from,
            edge.to,
            dot_escape(&edge.action)
        );
    }

    output.push_str("}\n");
    output
}

fn render_gexf(graph: &ExportGraph) -> String {
    let mut output = String::new();
    output.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    output.push_str("<gexf xmlns=\"http://www.gexf.net/1.3\" xmlns:viz=\"http://www.gexf.net/1.3/viz\" version=\"1.3\">\n");
    output.push_str("  <meta>\n");
    output.push_str("    <creator>baba_is_rust</creator>\n");
    let _ = writeln!(
        output,
        "    <description>{}</description>",
        xml_escape(&format!(
            "State space for {}; truncated={}; equivalence={}",
            graph.meta.start_level, graph.meta.truncated, graph.meta.equivalence
        ))
    );
    output.push_str("  </meta>\n");
    output.push_str("  <graph mode=\"static\" defaultedgetype=\"directed\">\n");
    output.push_str("    <attributes class=\"node\">\n");
    output.push_str("      <attribute id=\"status\" title=\"status\" type=\"string\" />\n");
    output.push_str(
        "      <attribute id=\"operation_sequence\" title=\"operation_sequence\" type=\"string\" />\n",
    );
    output.push_str("    </attributes>\n");
    output.push_str("    <attributes class=\"edge\">\n");
    output.push_str("      <attribute id=\"action\" title=\"action\" type=\"string\" />\n");
    output.push_str("    </attributes>\n");
    output.push_str("    <nodes>\n");

    for node in &graph.nodes {
        let (r, g, b) = node.status.rgb();
        let _ = writeln!(
            output,
            "      <node id=\"{}\" label=\"{} {}\">",
            xml_escape(&node.id),
            xml_escape(&node.id),
            xml_escape(&node_status_label(node))
        );
        output.push_str("        <attvalues>\n");
        let _ = writeln!(
            output,
            "          <attvalue for=\"status\" value=\"{}\" />",
            xml_escape(&node_status_label(node))
        );
        let _ = writeln!(
            output,
            "          <attvalue for=\"operation_sequence\" value=\"{}\" />",
            xml_escape(&node.operation_sequence)
        );
        output.push_str("        </attvalues>\n");
        let _ = writeln!(
            output,
            "        <viz:color r=\"{}\" g=\"{}\" b=\"{}\" />",
            r, g, b
        );
        let size = match node.status {
            NodeStatus::Continue => 4.0,
            NodeStatus::Lost => 7.0,
            NodeStatus::Won => 8.0,
        };
        let _ = writeln!(output, "        <viz:size value=\"{}\" />", size);
        output.push_str("      </node>\n");
    }

    output.push_str("    </nodes>\n");
    output.push_str("    <edges>\n");
    for (index, edge) in graph.edges.iter().enumerate() {
        let _ = writeln!(
            output,
            "      <edge id=\"E{}\" source=\"{}\" target=\"{}\" label=\"{}\">",
            index,
            xml_escape(&edge.from),
            xml_escape(&edge.to),
            xml_escape(&edge.action)
        );
        output.push_str("        <attvalues>\n");
        let _ = writeln!(
            output,
            "          <attvalue for=\"action\" value=\"{}\" />",
            xml_escape(&edge.action)
        );
        output.push_str("        </attvalues>\n");
        output.push_str("      </edge>\n");
    }
    output.push_str("    </edges>\n");
    output.push_str("  </graph>\n");
    output.push_str("</gexf>\n");
    output
}

fn render_graphml(graph: &ExportGraph) -> String {
    let mut output = String::new();
    output.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    output.push_str("<graphml xmlns=\"http://graphml.graphdrawing.org/xmlns\">\n");
    output.push_str(
        "  <key id=\"status\" for=\"node\" attr.name=\"status\" attr.type=\"string\" />\n",
    );
    output.push_str(
        "  <key id=\"operation_sequence\" for=\"node\" attr.name=\"operation_sequence\" attr.type=\"string\" />\n",
    );
    output.push_str(
        "  <key id=\"action\" for=\"edge\" attr.name=\"action\" attr.type=\"string\" />\n",
    );
    output.push_str("  <graph id=\"state_space\" edgedefault=\"directed\">\n");

    for node in &graph.nodes {
        let _ = writeln!(output, "    <node id=\"{}\">", xml_escape(&node.id));
        let _ = writeln!(
            output,
            "      <data key=\"status\">{}</data>",
            xml_escape(&node_status_label(node))
        );
        let _ = writeln!(
            output,
            "      <data key=\"operation_sequence\">{}</data>",
            xml_escape(&node.operation_sequence)
        );
        output.push_str("    </node>\n");
    }

    for (index, edge) in graph.edges.iter().enumerate() {
        let _ = writeln!(
            output,
            "    <edge id=\"E{}\" source=\"{}\" target=\"{}\">",
            index,
            xml_escape(&edge.from),
            xml_escape(&edge.to)
        );
        let _ = writeln!(
            output,
            "      <data key=\"action\">{}</data>",
            xml_escape(&edge.action)
        );
        output.push_str("    </edge>\n");
    }

    output.push_str("  </graph>\n");
    output.push_str("</graphml>\n");
    output
}

fn render_nodes_csv(graph: &ExportGraph) -> String {
    let mut output = String::from("id,index,status,operation_sequence\n");

    for node in &graph.nodes {
        let _ = writeln!(
            output,
            "{},{},{},{}",
            csv_escape(&node.id),
            node.index,
            csv_escape(&node_status_label(node)),
            csv_escape(&node.operation_sequence)
        );
    }

    output
}

fn render_edges_csv(graph: &ExportGraph) -> String {
    let mut output = String::from("id,from,to,action\n");

    for (index, edge) in graph.edges.iter().enumerate() {
        let _ = writeln!(
            output,
            "E{},{},{},{}",
            index,
            csv_escape(&edge.from),
            csv_escape(&edge.to),
            csv_escape(&edge.action)
        );
    }

    output
}

fn render_html(graph: &ExportGraph, output_stem: &str) -> String {
    let mut output = String::new();
    output.push_str("<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\">");
    output.push_str("<title>baba_is_rust state space</title>");
    output.push_str("<style>");
    output.push_str(
        "body{margin:0;font-family:'JetBrains Mono',Consolas,monospace;background:#f7f7f5;color:#202020;}\
         main{max-width:980px;margin:0 auto;padding:24px;}\
         h1{font-size:24px;margin:0 0 12px 0;}\
         p,li{font-size:14px;line-height:1.55;}\
         code{background:#ececea;padding:2px 5px;border-radius:4px;}\
         table{border-collapse:collapse;margin:16px 0;width:100%;}\
         td,th{border:1px solid #d0d0cc;padding:8px;text-align:left;font-size:13px;}\
         .warn{border-left:4px solid #b88700;background:#fff7dc;padding:10px 14px;}",
    );
    output.push_str("</style></head><body><main>");
    let _ = write!(
        output,
        "<h1>State Space: {}</h1>\
         <p>nodes: {} | edges: {} | truncated: {}</p>\
         <p>equivalence: {}</p>",
        html_escape(&graph.meta.start_level),
        graph.meta.node_count,
        graph.meta.edge_count,
        graph.meta.truncated,
        html_escape(&graph.meta.equivalence)
    );

    if graph.meta.truncated {
        output.push_str(
            "<div class=\"warn\"><p>当前导出已截断。外部工具只会显示已展开的前缀图，不代表完整状态空间闭包。</p></div>",
        );
    }

    output.push_str("<h2>Recommended External Files</h2><table><tr><th>file</th><th>use</th></tr>");
    for (suffix, description) in [
        (
            "gexf",
            "Gephi and other graph tools; includes status color metadata.",
        ),
        (
            "graphml",
            "Graphia, yEd, Cytoscape, and other graph tools that prefer GraphML.",
        ),
        (
            "nodes.csv",
            "Node table for custom pipelines; operation_sequence uses udlrwe for up/down/left/right/wait/enter.",
        ),
        ("edges.csv", "Edge table for custom pipelines."),
        ("json", "Full raw export, including board/rule details."),
        (
            "dot",
            "Graphviz/debug export; not suitable for this graph size.",
        ),
    ] {
        let _ = write!(
            output,
            "<tr><td><a href=\"{0}.{1}\"><code>{0}.{1}</code></a></td><td>{2}</td></tr>",
            html_escape(output_stem),
            suffix,
            html_escape(description)
        );
    }
    output.push_str("</table>");
    output.push_str(
        "<h2>3D Force Layout</h2>\
         <p>For a 3D force-directed view with edge constraints and node repulsion, import the GraphML/GEXF export into a dedicated graph visualizer such as Graphia or Gephi-family tooling rather than rendering this graph in a browser page.</p>\
         <p>Color by <code>status</code>: <code>lost</code> red, <code>won:level-name</code> blue, <code>continue</code> gray. Edge labels are stored as <code>action</code>. Node metadata <code>operation_sequence</code> uses <code>udlrwe</code> for up/down/left/right/wait/enter.</p>",
    );
    output.push_str("</main></body></html>");
    output
}

fn status_label(status: NodeStatus) -> &'static str {
    match status {
        NodeStatus::Continue => "continue",
        NodeStatus::Lost => "lost",
        NodeStatus::Won => "won",
    }
}

fn node_status_label(node: &ExportNode) -> String {
    match node.status {
        NodeStatus::Won => format!("won:{}", node.level),
        _ => status_label(node.status).to_string(),
    }
}

fn dot_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn xml_escape(value: &str) -> String {
    html_escape(value).replace('\'', "&apos;")
}

fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn csv_escape(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn format_duration(duration: Duration) -> String {
    let total = duration.as_secs();
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;

    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}
