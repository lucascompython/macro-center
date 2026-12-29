use super::graph::*;
use rapidhash::RapidHashMap as Map;
use serde_json::Value;
use std::{borrow::Cow, cell::RefCell};

pub type Values = Map<String, Value>;

#[derive(Default)]
pub struct Persistent {
    pub values: Values,
    pub dirty: bool,
}

#[derive(Default)]
pub struct Frame {
    pub graph: usize,
    pub vars: Values,
    pub inputs: Values,
    pub results: Map<usize, Value>,
    pub exits: Vec<String>,
}

impl Frame {
    pub fn reset(&mut self, graph: &Graph, store: &Persistent) {
        // Preserve allocated keys for declared variables across repeat ticks.
        if self.vars.len() > graph.variables.len() {
            self.vars
                .retain(|name, _| graph.variables.contains_key(name));
        }
        self.results.clear();
        self.exits.clear();
        for (name, var) in &graph.variables {
            let value = if var.persistent {
                store.values.get(name).unwrap_or(&var.value)
            } else {
                &var.value
            };
            if let Some(slot) = self.vars.get_mut(name) {
                slot.clone_from(value);
            } else {
                self.vars.insert(name.clone(), value.clone());
            }
        }
    }
}

pub fn assign(
    graphs: &[Graph],
    frames: &mut [Frame],
    store: &mut Persistent,
    name: &str,
    value: Value,
    scope: &str,
) {
    let last = frames.len() - 1;
    let owner = if scope == "local" {
        last
    } else {
        frames
            .iter()
            .rposition(|f| f.vars.contains_key(name))
            .unwrap_or(last)
    };
    let frame = &mut frames[owner];
    if scope == "persistent"
        || graphs[frame.graph]
            .variables
            .get(name)
            .is_some_and(|v| v.persistent)
    {
        store.dirty = true;
        if let Some(slot) = store.values.get_mut(name) {
            slot.clone_from(&value);
        } else {
            store.values.insert(name.into(), value.clone());
        }
    }
    if let Some(slot) = frame.vars.get_mut(name) {
        *slot = value;
    } else {
        frame.vars.insert(name.into(), value);
    }
}

pub fn number(value: &Value) -> f64 {
    match value {
        Value::Bool(v) => u8::from(*v) as f64,
        Value::Number(v) => v.as_f64().unwrap_or_default(),
        Value::Null => 0.,
        Value::String(v) if v.trim().is_empty() => 0.,
        Value::Array(a) if a.is_empty() => 0.,
        Value::Array(a) if a.len() == 1 => number(&a[0]),
        Value::String(v) => v.trim().parse().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

pub fn text(value: &Value) -> Cow<'_, str> {
    match value {
        Value::String(s) => Cow::Borrowed(s),
        Value::Object(_) => Cow::Borrowed("[object Object]"),
        Value::Array(a) => {
            let mut s = String::new();
            for (i, v) in a.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                if !v.is_null() {
                    s.push_str(&text(v));
                }
            }
            Cow::Owned(s)
        }
        Value::Number(v) if v.is_f64() => Cow::Owned(number(value).to_string()),
        _ => Cow::Owned(value.to_string()),
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(v) => *v,
        Value::String(v) => !v.is_empty(),
        Value::Number(_) => number(value) != 0.,
        _ => true,
    }
}

fn equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(_), Value::Number(_)) => number(left) == number(right),
        (Value::Array(_), _) | (Value::Object(_), _) => std::ptr::eq(left, right),
        _ => left == right,
    }
}

fn compare(left: &Value, op: &str, right: &Value) -> bool {
    match op {
        "equals" => equal(left, right),
        "notEquals" => !equal(left, right),
        "greaterThan" => number(left) > number(right),
        "greaterThanOrEqual" => number(left) >= number(right),
        "lessThan" => number(left) < number(right),
        "lessThanOrEqual" => number(left) <= number(right),
        "contains" => text(left).contains(text(right).as_ref()),
        "startsWith" => text(left).starts_with(text(right).as_ref()),
        "endsWith" => text(left).ends_with(text(right).as_ref()),
        _ => truthy(left),
    }
}

pub fn update(current: &Value, op: &str, input: &Value) -> Value {
    match op {
        "increment" => (number(current) + number(input)).into(),
        "decrement" => (number(current) - number(input)).into(),
        "toggle" => (!truthy(current)).into(),
        "clear" => Value::Null,
        "set" => input.clone(),
        "append" => {
            let mut s = String::new();
            if !current.is_null() {
                s.push_str(&text(current));
            }
            if !input.is_null() {
                s.push_str(&text(input));
            }
            s.into()
        }
        _ => current.clone(),
    }
}

pub struct Eval<'a> {
    pub graph: &'a Graph,
    pub frames: &'a [Frame],
    comparisons: RefCell<Map<usize, bool>>,
}

impl<'a> Eval<'a> {
    // Each execution step borrows an immutable view of the current variables.
    pub fn new(graph: &'a Graph, frames: &'a [Frame]) -> Self {
        Self {
            graph,
            frames,
            comparisons: RefCell::default(),
        }
    }

    pub fn variable(&self, name: &str) -> &'a Value {
        self.frames
            .iter()
            .rev()
            .find_map(|f| f.vars.get(name))
            .unwrap_or(&Value::Null)
    }

    pub fn source(&self, source: &Source, depth: usize) -> Result<Cow<'a, Value>, String> {
        let node = &self.graph.nodes[source.node];
        let value = match node.op {
            Op::Get | Op::Set | Op::Update => self.variable(field(&node.data, "variableName", "")),
            Op::Compare => {
                if let Some(&value) = self.comparisons.borrow().get(&source.node) {
                    return Ok(Cow::Owned(value.into()));
                }
                if depth >= self.graph.nodes.len() || depth >= 256 {
                    return Err("Cyclic or excessively nested comparison".into());
                }
                let result = self.condition(node, depth + 1)?;
                self.comparisons.borrow_mut().insert(source.node, result);
                return Ok(Cow::Owned(result.into()));
            }
            Op::Shell | Op::Sub(_) => self
                .frames
                .last()
                .unwrap()
                .results
                .get(&source.node)
                .map_or(&Value::Null, |v| &v[&source.output]),
            Op::Pass if node.data.get("value").is_some() => &node.data["value"],
            _ => &node.data[&source.output],
        };
        Ok(Cow::Borrowed(value))
    }

    fn connected(
        &self,
        node: &Node,
        name: &str,
        depth: usize,
    ) -> Result<Option<Cow<'a, Value>>, String> {
        match node.inputs.get(name) {
            Some(Input::Boundary(id)) => Ok(self
                .frames
                .last()
                .unwrap()
                .inputs
                .get(id)
                .filter(|v| !v.is_null())
                .map(Cow::Borrowed)),
            Some(Input::Edge(src)) => self.source(src, depth).map(Some),
            None => Ok(None),
        }
    }

    pub fn input(&self, node: &'a Node, name: &str) -> Result<Cow<'a, Value>, String> {
        Ok(self
            .connected(node, name, 0)?
            .unwrap_or_else(|| Cow::Borrowed(&node.data[name])))
    }

    pub fn numeric(&self, node: &'a Node, name: &str, default: f64) -> Result<f64, String> {
        let v = self.input(node, name)?;
        if v.is_null() && !node.inputs.contains_key(name) {
            return Ok(default);
        }
        Ok(number(&v))
    }

    pub fn string(
        &self,
        node: &'a Node,
        name: &str,
        default: &'a str,
    ) -> Result<Cow<'a, str>, String> {
        match self.input(node, name)? {
            Cow::Borrowed(Value::Null) if !node.inputs.contains_key(name) => {
                Ok(Cow::Borrowed(default))
            }
            Cow::Borrowed(v) => Ok(text(v)),
            Cow::Owned(v) => Ok(Cow::Owned(text(&v).into_owned())),
        }
    }

    pub fn condition(&self, node: &'a Node, depth: usize) -> Result<bool, String> {
        let expr = &node.data["conditionExpression"];
        let left = self.connected(node, "left", depth)?;
        let right = self.connected(node, "right", depth)?;
        if expr.is_null() && left.is_none() {
            let raw = field(&node.data, "condition", "true");
            if raw.is_empty() {
                return Ok(true);
            }
            let raw = raw.trim();
            return Ok(!raw.is_empty()
                && raw != "false"
                && raw != "null"
                && raw.parse::<f64>() != Ok(0.));
        }
        let operand = |v: &'a Value| {
            if v["source"] == "variable" {
                &Value::Null
            } else {
                &v["value"]
            }
        };
        Ok(compare(
            left.as_deref().unwrap_or_else(|| operand(&expr["left"])),
            field(expr, "operator", "truthy"),
            right.as_deref().unwrap_or_else(|| operand(&expr["right"])),
        ))
    }
}
