use libmacrocenter::types::{ActionMode, CoordinateMode, MouseButton, ScrollAxis};
use rapidhash::RapidHashMap as Map;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Deserialize)]
pub struct Project {
    nodes: Vec<RawNode>,
    edges: Vec<Edge>,
    #[serde(default)]
    variables: Vec<Variable>,
    #[serde(default)]
    submacros: Vec<Definition>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Definition {
    id: String,
    nodes: Vec<RawNode>,
    edges: Vec<Edge>,
    variables: Vec<Variable>,
    entry_node_ids: Vec<String>,
    trigger_outputs: Vec<Port>,
    value_inputs: Vec<Port>,
    boundary_value_inputs: Vec<Value>,
    value_output_bindings: Vec<Value>,
    boundary_outputs: Vec<Value>,
}

#[derive(Deserialize)]
struct RawNode {
    id: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    data: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Edge {
    source: String,
    target: String,
    source_handle: Option<String>,
    target_handle: Option<String>,
    #[serde(default)]
    data: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Variable {
    name: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub default_value: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Port {
    pub id: String,
    #[serde(default, rename = "type")]
    kind: String,
    pub default_value: Option<Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Once,
    Hold,
    Toggle,
}

pub struct Binding {
    pub shortcut: String,
    pub node: usize,
    pub mode: Mode,
    pub interval: Duration,
}

pub enum Op {
    Pass,
    Text,
    Key(ActionMode),
    Mouse(ActionMode, MouseButton),
    Move(CoordinateMode),
    Scroll(ScrollAxis),
    Delay,
    Shell,
    Set,
    Update,
    Get,
    Compare,
    Condition,
    Repeat,
    Each,
    While,
    Break,
    Continue,
    Sub(usize),
}

pub struct Source {
    pub node: usize,
    pub output: String,
}

pub enum Input {
    Edge(Source),
    Boundary(String),
}

#[derive(Default)]
pub struct Route {
    pub targets: Vec<usize>,
    pub boundaries: Vec<String>,
}

pub struct Node {
    pub op: Op,
    pub recorded_timing: bool,
    pub data: Value,
    pub inputs: Map<String, Input>,
    pub routes: Map<String, Route>,
    pub next: Route,
}

pub struct InitialValue {
    pub persistent: bool,
    pub value: Value,
}

pub struct Graph {
    pub nodes: Vec<Node>,
    pub variables: Map<String, InitialValue>,
    pub entries: Vec<usize>,
    pub inputs: Vec<Port>,
    pub outputs: Vec<(String, Source)>,
    pub default_exit: String,
}

pub struct Program {
    pub graphs: Vec<Graph>,
    pub bindings: Vec<Binding>,
}

pub const FLOW: &str = "flow:out";

pub fn field<'a>(data: &'a Value, name: &str, default: &'a str) -> &'a str {
    data[name].as_str().unwrap_or(default)
}

fn default_value(kind: &str) -> Value {
    match kind {
        "boolean" => Value::Bool(false),
        "number" => 0.into(),
        "point" => json!({"x":0,"y":0}),
        "list" => Value::Array(Vec::new()),
        _ => Value::String(String::new()),
    }
}

fn output(handle: &str) -> String {
    handle.strip_prefix("value:").unwrap_or("value").to_owned()
}

fn parse_mode<T: std::str::FromStr>(value: &str) -> Result<T, String>
where
    T::Err: std::fmt::Display,
{
    value.parse().map_err(|e: T::Err| e.to_string())
}

// Comparisons are the only recursively evaluated value sources. A trigger
// cycle or a read of a stored variable does not imply a value cycle.
fn validate_inputs(nodes: &[Node]) -> Result<(), String> {
    let mut visiting = vec![false; nodes.len()];
    let mut done = vec![false; nodes.len()];
    let mut stack = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        if matches!(node.op, Op::Key(_)) && !node.inputs.contains_key("key") {
            libmacrocenter::input::parse_key_identity(field(&node.data, "key", ""))
                .map_err(|e| format!("Key node {}: {e}", index + 1))?;
        }
        if !matches!(node.op, Op::Compare) || done[index] {
            continue;
        }
        stack.push((index, false));
        while let Some((id, exit)) = stack.pop() {
            if exit {
                visiting[id] = false;
                done[id] = true;
            } else if visiting[id] {
                return Err("Cyclic comparison dependency".into());
            } else if !done[id] {
                visiting[id] = true;
                stack.push((id, true));
                for name in ["left", "right"] {
                    if let Some(Input::Edge(source)) = nodes[id].inputs.get(name)
                        && matches!(nodes[source.node].op, Op::Compare)
                    {
                        stack.push((source.node, false));
                    }
                }
            }
        }
    }
    Ok(())
}

impl Project {
    pub fn compile(self) -> Result<Program, String> {
        let mut ids = Map::default();
        for (index, sub) in self.submacros.iter().enumerate() {
            if ids.insert(sub.id.clone(), index + 1).is_some() {
                return Err(format!("Duplicate submacro {}", sub.id));
            }
        }
        let mut bindings = Vec::new();
        let mut graphs = Vec::with_capacity(ids.len() + 1);
        let root = Definition {
            nodes: self.nodes,
            edges: self.edges,
            variables: self.variables,
            ..Definition::default()
        };
        for def in std::iter::once(root).chain(self.submacros) {
            let mut indices = Map::default();
            let mut nodes = Vec::with_capacity(def.nodes.len());
            for raw in def.nodes {
                let index = nodes.len();
                if indices.insert(raw.id, index).is_some() {
                    return Err("Duplicate node ID".into());
                }
                let mut data = raw.data;
                let op = match raw.kind.as_str() {
                    "keyBindNode" if graphs.is_empty() => {
                        let shortcut = field(&data, "shortcut", "").trim();
                        if !shortcut.is_empty() {
                            let mode = match data["executionMode"].as_str() {
                                Some("toggle") => Mode::Toggle,
                                Some("hold") => Mode::Hold,
                                _ => Mode::Once,
                            };
                            let ms = data["intervalMs"]
                                .as_u64()
                                .unwrap_or(250)
                                .clamp(1, 2147483647);
                            bindings.push(Binding {
                                shortcut: shortcut.into(),
                                node: index,
                                mode,
                                interval: Duration::from_millis(ms),
                            });
                        }
                        Op::Pass
                    }
                    "typeNode" => Op::Text,
                    "keyNode" => Op::Key(parse_mode(field(&data, "mode", "click"))?),
                    "mousePressNode" => Op::Mouse(
                        parse_mode(field(&data, "mode", "click"))?,
                        parse_mode(field(&data, "button", "left"))?,
                    ),
                    "mouseMoveNode" => {
                        Op::Move(parse_mode(field(&data, "coordinateMode", "absolute"))?)
                    }
                    "scrollMouseNode" => Op::Scroll(parse_mode(field(&data, "axis", "vertical"))?),
                    "delayNode" => Op::Delay,
                    "shellCommandNode" => Op::Shell,
                    "setVariableNode" => {
                        if data["value"].is_null() {
                            data["value"] = default_value(field(&data, "valueType", "text"));
                        }
                        Op::Set
                    }
                    "updateVariableNode" => Op::Update,
                    "getVariableNode" => Op::Get,
                    "compareNode" => Op::Compare,
                    "conditionalNode" => Op::Condition,
                    "repeatLoopNode" => Op::Repeat,
                    "forEachLoopNode" => Op::Each,
                    "whileLoopNode" => Op::While,
                    "breakLoopNode" => Op::Break,
                    "continueLoopNode" => Op::Continue,
                    "submacroNode" => ids
                        .get(field(&data, "definitionId", ""))
                        .copied()
                        .map(Op::Sub)
                        .unwrap_or(Op::Pass),
                    _ => Op::Pass,
                };
                nodes.push(Node {
                    op,
                    recorded_timing: data["recordedTiming"] == true,
                    data,
                    inputs: Map::default(),
                    routes: Map::default(),
                    next: Route::default(),
                });
            }
            let lookup = |id: &str| {
                indices
                    .get(id)
                    .copied()
                    .ok_or_else(|| format!("Unknown graph node {id}"))
            };
            for edge in def.edges {
                let source = lookup(&edge.source)?;
                let target = lookup(&edge.target)?;
                let from = edge.source_handle.as_deref().unwrap_or(FLOW);
                let to = edge.target_handle.as_deref().unwrap_or("");
                let value = match edge.data["kind"].as_str() {
                    Some("trigger") => false,
                    Some("value") => true,
                    _ => from.starts_with("value:") || to.starts_with("value:"),
                };
                if value {
                    if let Some(name) = to.strip_prefix("value:") {
                        nodes[target].inputs.insert(
                            name.into(),
                            Input::Edge(Source {
                                node: source,
                                output: output(from),
                            }),
                        );
                    }
                } else {
                    nodes[source]
                        .routes
                        .entry(from.into())
                        .or_default()
                        .targets
                        .push(target);
                }
            }
            for input in def.boundary_value_inputs {
                let n = lookup(field(&input, "targetNodeId", ""))?;
                if let Some(name) = field(&input, "targetHandle", "").strip_prefix("value:") {
                    nodes[n].inputs.insert(
                        name.into(),
                        Input::Boundary(field(&input, "inputId", "").into()),
                    );
                }
            }
            validate_inputs(&nodes)?;
            for exit in def.boundary_outputs {
                let n = lookup(field(&exit, "sourceNodeId", ""))?;
                nodes[n]
                    .routes
                    .entry(field(&exit, "sourceHandle", FLOW).into())
                    .or_default()
                    .boundaries
                    .push(format!("out:{}", field(&exit, "outputId", "")));
            }
            // The common straight-through path needs no handle lookup at runtime.
            for node in &mut nodes {
                node.next = node.routes.remove(FLOW).unwrap_or_default();
            }
            let mut outputs = Vec::new();
            for binding in def.value_output_bindings {
                outputs.push((
                    field(&binding, "outputId", "").into(),
                    Source {
                        node: lookup(field(&binding, "sourceNodeId", ""))?,
                        output: output(field(&binding, "sourceHandle", "")),
                    },
                ));
            }
            let mut inputs = def.value_inputs;
            for port in &mut inputs {
                if port.default_value.is_none() {
                    port.default_value = Some(default_value(&port.kind));
                }
            }
            let entries = def
                .entry_node_ids
                .iter()
                .map(|id| lookup(id))
                .collect::<Result<_, _>>()?;
            let default_exit = format!(
                "out:{}",
                def.trigger_outputs
                    .first()
                    .map_or("done", |p| p.id.as_str())
            );
            let variables = def
                .variables
                .into_iter()
                .map(|v| {
                    (
                        v.name,
                        InitialValue {
                            persistent: v.scope == "persistent",
                            value: v.default_value,
                        },
                    )
                })
                .collect();
            graphs.push(Graph {
                nodes,
                variables,
                entries,
                inputs,
                outputs,
                default_exit,
            });
        }
        Ok(Program { graphs, bindings })
    }
}
