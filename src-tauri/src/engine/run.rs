use super::{Host, graph::*, values::*};
use libmacrocenter::types::ActionMode;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    sync::mpsc::UnboundedReceiver,
    time::{Instant, sleep_until},
};

enum Step {
    Visit(usize),
    Loop {
        node: usize,
        index: usize,
        count: usize,
        items: Value,
    },
    Return(usize),
}

#[derive(Default)]
struct Execution {
    frames: Vec<Frame>,
    stack: Vec<Step>,
    dirty: bool,
    last_report: Option<Instant>,
}

impl Execution {
    fn route(&mut self, node: &Node, handle: &str) {
        let route = if handle == FLOW {
            &node.next
        } else if let Some(route) = node.routes.get(handle) {
            route
        } else {
            return;
        };
        for id in &route.boundaries {
            let exits = &mut self.frames.last_mut().unwrap().exits;
            if !exits.contains(id) {
                exits.push(id.clone());
            }
        }
        self.stack
            .extend(route.targets.iter().rev().copied().map(Step::Visit));
    }

    fn report(&mut self, host: &Host, force: bool) {
        if !self.dirty
            || (!force
                && self
                    .last_report
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(33)))
        {
            return;
        }
        self.last_report = Some(Instant::now());
        self.dirty = false;
        host.report(&self.frames[0].vars);
    }

    fn set(&mut self, host: &Host, name: &str, value: Value, scope: &str) {
        assign(
            &host.program.graphs,
            &mut self.frames,
            &mut host.store.borrow_mut(),
            name,
            value,
            scope,
        );
        self.dirty = true;
    }

    fn loop_control(&mut self, graphs: &[Graph], stop: bool) -> Result<(), String> {
        while let Some(step) = self.stack.pop() {
            match step {
                Step::Loop { node, .. } => {
                    if stop {
                        let graph = &graphs[self.frames.last().unwrap().graph];
                        self.route(&graph.nodes[node], "done");
                    } else {
                        self.stack.push(step)
                    }
                    return Ok(());
                }
                Step::Return(_) => {
                    self.frames.pop();
                }
                _ => {}
            }
        }
        Err("Break or Continue used outside a loop".into())
    }

    async fn execute(&mut self, host: &Host, binding: &Binding) -> Result<(), String> {
        let graphs = &host.program.graphs;
        self.stack.clear();
        self.frames.truncate(1);
        if self.frames.is_empty() {
            self.frames.push(Frame::default());
        }
        self.frames[0].reset(&graphs[0], &host.store.borrow());
        self.dirty |= !graphs[0].variables.is_empty();
        self.stack.push(Step::Visit(binding.node));
        let mut budget = 128;
        while let Some(step) = self.stack.pop() {
            if budget == 0 {
                self.report(host, false);
                tokio::task::yield_now().await;
                budget = 128;
            }
            if host.stopping() {
                return Ok(());
            }
            budget -= 1;
            let graph = &graphs[self.frames.last().unwrap().graph];
            let eval = Eval {
                graph,
                frames: &self.frames,
            };
            let index = match step {
                Step::Return(caller) => {
                    let mut results = serde_json::Map::new();
                    for (name, src) in &graph.outputs {
                        results.insert(name.clone(), eval.source(src, 0)?.into_owned());
                    }
                    let child = self.frames.pop().unwrap();
                    let parent = self.frames.last_mut().unwrap();
                    parent.results.insert(caller, Value::Object(results));
                    let node = &graphs[parent.graph].nodes[caller];
                    if child.exits.is_empty() {
                        self.route(node, &graph.default_exit)
                    } else {
                        for exit in child.exits.iter().rev() {
                            self.route(node, exit)
                        }
                    }
                    continue;
                }
                Step::Loop {
                    node,
                    index,
                    count,
                    mut items,
                } => {
                    let n = &graph.nodes[node];
                    if index >= count {
                        self.route(n, "done");
                        continue;
                    }
                    if let Some(list) = items.as_array_mut() {
                        self.set(
                            host,
                            field(&n.data, "itemVariable", "item"),
                            list[index].take(),
                            "macro",
                        );
                    }
                    self.set(
                        host,
                        field(&n.data, "indexVariable", "index"),
                        index.into(),
                        "macro",
                    );
                    if matches!(n.op, Op::While)
                        && !(Eval {
                            graph,
                            frames: &self.frames,
                        })
                        .condition(n, 0)?
                    {
                        self.route(n, "done");
                        continue;
                    }
                    self.stack.push(Step::Loop {
                        node,
                        index: index + 1,
                        count,
                        items,
                    });
                    self.route(n, "body");
                    continue;
                }
                Step::Visit(i) => i,
            };
            let node = &graph.nodes[index];
            let data = &node.data;
            match node.op {
                Op::Pass | Op::Compare | Op::Get => {}
                Op::Text => {
                    let text = eval.string(node, "text", "")?;
                    host.input
                        .borrow_mut()
                        .device
                        .type_text(&text)
                        .map_err(|e| e.to_string())?;
                }
                Op::Key(mode) => {
                    let key = eval.string(node, "key", "")?;
                    let mut input = host.input.borrow_mut();
                    input
                        .device
                        .key_action(&key, mode)
                        .map_err(|e| e.to_string())?;
                    match mode {
                        ActionMode::Press => {
                            input.keys.insert(key.into_owned(), binding.node);
                        }
                        ActionMode::Release => {
                            input.keys.remove(key.as_ref());
                        }
                        _ => {}
                    }
                }
                Op::Mouse(mode, default) => {
                    let button = if !node.inputs.contains_key("button") {
                        Ok(default)
                    } else {
                        eval.string(node, "button", "left")?.parse()
                    }
                    .map_err(|e: libmacrocenter::error::MacroCenterError| e.to_string())?;
                    let mut input = host.input.borrow_mut();
                    input
                        .device
                        .mouse_click(button, mode)
                        .map_err(|e| e.to_string())?;
                    match mode {
                        ActionMode::Press => {
                            input.buttons[button as usize] = Some((button, binding.node));
                        }
                        ActionMode::Release => {
                            input.buttons[button as usize] = None;
                        }
                        _ => {}
                    }
                }
                Op::Move(mode) => {
                    let x = eval.numeric(node, "x", 0.)? as i32;
                    let y = eval.numeric(node, "y", 0.)? as i32;
                    host.input
                        .borrow_mut()
                        .device
                        .mouse_move(x, y, mode)
                        .map_err(|e| e.to_string())?;
                }
                Op::Scroll(axis) => {
                    let amount = eval.numeric(node, "amount", 0.)? as i32;
                    host.input
                        .borrow_mut()
                        .device
                        .scroll(axis, amount)
                        .map_err(|e| e.to_string())?;
                }
                Op::Delay => {
                    let delay = (eval.numeric(node, "delay", 1000.)? as u64).min(2147483647);
                    self.report(host, delay >= 33);
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                }
                Op::Shell => {
                    let command = eval.string(node, "command", "")?.into_owned();
                    let timeout = eval.numeric(node, "timeoutMs", 0.)? as u64;
                    let env = eval.string(node, "env", "")?.into_owned();
                    let cwd = eval.string(node, "cwd", "")?.into_owned();
                    self.report(host, true);
                    let app = host
                        .app
                        .as_ref()
                        .ok_or("Shell requires a Tauri application")?;
                    let result = crate::shell_command::execute_shell_command(
                        app,
                        command,
                        timeout,
                        env,
                        cwd,
                        data["runInBackground"].as_bool().unwrap_or(false),
                    )
                    .await;
                    let value = match result {
                        Ok(v) => serde_json::to_value(v).map_err(|e| e.to_string())?,
                        Err(error) => json!({"stdout":"","stderr":error,"exitCode":1}),
                    };
                    self.frames.last_mut().unwrap().results.insert(index, value);
                }
                Op::Set | Op::Update => {
                    let name = field(data, "variableName", "").trim();
                    if !name.is_empty() {
                        let value = eval.input(node, "value")?;
                        if matches!(node.op, Op::Set) {
                            self.set(
                                host,
                                name,
                                value.into_owned(),
                                field(data, "scope", "macro"),
                            );
                        } else {
                            let fallback = Value::from(1);
                            let operand = if value.is_null() && !node.inputs.contains_key("value") {
                                &fallback
                            } else {
                                &value
                            };
                            let next = update(
                                eval.variable(name),
                                field(data, "operation", "increment"),
                                operand,
                            );
                            self.set(host, name, next, "macro");
                        }
                    }
                }
                Op::Condition => {
                    let branch = if eval.condition(node, 0)? {
                        "true"
                    } else {
                        "false"
                    };
                    self.route(node, branch);
                    continue;
                }
                Op::While | Op::Repeat | Op::Each => {
                    let mut items = Value::Null;
                    let count = match node.op {
                        Op::Each => {
                            items = eval.input(node, "items")?.into_owned();
                            items.as_array().map_or(0, Vec::len)
                        }
                        Op::Repeat => eval.numeric(node, "iterations", 0.)? as usize,
                        _ => data["maxIterations"].as_u64().unwrap_or(100) as usize,
                    };
                    self.stack.push(Step::Loop {
                        node: index,
                        index: 0,
                        count,
                        items,
                    });
                    continue;
                }
                Op::Break | Op::Continue => {
                    self.loop_control(graphs, matches!(node.op, Op::Break))?;
                    continue;
                }
                Op::Sub(id) => {
                    if self.frames.iter().any(|frame| frame.graph == id) {
                        return Err("Recursive submacro call".into());
                    }
                    let sub = &graphs[id];
                    let mut child = Frame {
                        graph: id,
                        ..Frame::default()
                    };
                    child.reset(sub, &host.store.borrow());
                    for port in &sub.inputs {
                        let value = if node.inputs.contains_key(&port.id) {
                            eval.input(node, &port.id)?.into_owned()
                        } else {
                            port.default_value.clone().unwrap_or_default()
                        };
                        child.inputs.insert(port.id.clone(), value);
                    }
                    self.frames.push(child);
                    self.stack.push(Step::Return(index));
                    self.stack
                        .extend(sub.entries.iter().rev().copied().map(Step::Visit));
                    continue;
                }
            }
            self.route(node, FLOW);
        }
        self.report(host, false);
        Ok(())
    }

    async fn repeat(&mut self, host: &Host, binding: &Binding) -> Result<(), String> {
        let mut deadline = Instant::now();
        loop {
            self.execute(host, binding).await?;
            if binding.mode == Mode::Once || host.stopping() {
                return Ok(());
            }
            deadline += binding.interval;
            let now = Instant::now();
            if deadline < now {
                let late = now.duration_since(deadline).as_nanos();
                let period = binding.interval.as_nanos();
                deadline = now + Duration::from_nanos(((period - late % period) % period) as u64);
            }
            sleep_until(deadline).await;
        }
    }
}

pub async fn listen(host: std::rc::Rc<Host>, id: usize, mut events: UnboundedReceiver<bool>) {
    let binding = &host.program.bindings[id];
    let mut execution = Execution::default();
    while let Some(pressed) = events.recv().await {
        if !pressed {
            continue;
        }
        if host.stopping() {
            break;
        }
        let result = {
            let work = execution.repeat(&host, binding);
            tokio::pin!(work);
            loop {
                tokio::select! {
                    biased;
                    result = &mut work => break Some(result),
                    event = events.recv() => {
                        let Some(pressed) = event else { return };
                        if matches!((binding.mode, pressed), (Mode::Toggle, true) | (Mode::Hold, false)) {
                            break None;
                        }
                    }
                }
            }
        };
        execution.report(&host, true);
        if !matches!(result, Some(Ok(()))) {
            host.input.borrow_mut().release(Some(binding.node));
        }
        if let Some(Err(message)) = result {
            host.error(message);
        }
    }
}
