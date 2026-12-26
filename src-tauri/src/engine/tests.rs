use super::*;
use libmacrocenter::{
    error::Result,
    types::{CoordinateMode, ScrollAxis},
};
use serde_json::{Value, json};
use tokio::time::{Duration, sleep};

#[derive(Default, Clone)]
struct Device(Rc<RefCell<Vec<String>>>);
impl EmitterBackend for Device {
    fn type_text(&mut self, text: &str) -> Result<()> {
        self.0.borrow_mut().push(text.to_owned());
        Ok(())
    }
    fn key_action(&mut self, key: &str, mode: ActionMode) -> Result<()> {
        self.type_text(&format!("{key}:{mode}"))
    }
    fn mouse_click(&mut self, button: MouseButton, mode: ActionMode) -> Result<()> {
        self.type_text(&format!("{button}:{mode}"))
    }
    fn mouse_move(&mut self, x: i32, y: i32, mode: CoordinateMode) -> Result<()> {
        self.type_text(&format!("{x},{y}:{mode}"))
    }
    fn scroll(&mut self, axis: ScrollAxis, amount: i32) -> Result<()> {
        self.type_text(&format!("{axis}:{amount}"))
    }
}

fn project(nodes: Value, edges: Value) -> Value {
    let mut p = json!({"nodes":nodes,"edges":edges});
    p["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"start","type":"keyBindNode","data":{"shortcut":"Ctrl+A"}}));
    p["edges"]
        .as_array_mut()
        .unwrap()
        .push(json!({"source":"start","target":"a"}));
    p
}

fn host(p: Value) -> (Rc<Host>, Device) {
    let program = serde_json::from_value::<Project>(p)
        .unwrap()
        .compile()
        .unwrap();
    let device = Device::default();
    (
        Rc::new(Host {
            program,
            input: RefCell::new(Input::new(device.clone())),
            store: RefCell::default(),
            stop: Arc::default(),
            updates: Channel::new(|_| Ok(())),
            app: None,
        }),
        device,
    )
}

fn clicker(mode: &str) -> Value {
    let mut p = project(
        json!([{"id":"a","type":"mousePressNode","data":{}}]),
        json!([]),
    );
    p["nodes"][1]["data"]["executionMode"] = mode.into();
    p
}

async fn tick(ms: u64) {
    sleep(Duration::from_millis(ms)).await;
}

#[tokio::test(start_paused = true)]
async fn toggle_four_per_second_and_second_press_stops() {
    let (h, d) = host(clicker("toggle"));
    let (tx, rx) = mpsc::unbounded_channel();
    tx.send(true).unwrap();
    tx.send(false).unwrap();
    tokio::join!(h.clone().drive(vec![rx]), async {
        tick(950).await;
        assert_eq!(*d.0.borrow(), ["left:click"; 4]);
        tx.send(true).unwrap();
        tick(500).await;
        assert_eq!(d.0.borrow().len(), 4);
        h.stop.request();
    });
}

#[tokio::test(start_paused = true)]
async fn once_and_hold_are_independent() {
    let mut p = clicker("hold");
    p["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"b","type":"keyBindNode","data":{"shortcut":"B"}}));
    p["edges"]
        .as_array_mut()
        .unwrap()
        .push(json!({"source":"b","target":"a"}));
    let (h, d) = host(p);
    let (tx, rx) = mpsc::unbounded_channel();
    let (other, second) = mpsc::unbounded_channel();
    tx.send(true).unwrap();
    other.send(true).unwrap();
    tokio::join!(h.clone().drive(vec![rx, second]), async {
        tick(310).await;
        tx.send(false).unwrap();
        tick(1000).await;
        assert_eq!(d.0.borrow().len(), 3);
        h.stop.request();
    });
}

#[tokio::test(start_paused = true)]
async fn emergency_cancels_wait_and_releases_input() {
    let (h, d) = host(project(
        json!([
            {"id":"a","type":"keyNode","data":{"key":"Z","mode":"press"}},
            {"id":"b","type":"delayNode","data":{"delay":60000}},
            {"id":"c","type":"mousePressNode"}
        ]),
        json!([{"source":"a","target":"b"},{"source":"b","target":"c"}]),
    ));
    let (tx, rx) = mpsc::unbounded_channel();
    tx.send(true).unwrap();
    tokio::join!(h.clone().drive(vec![rx]), async {
        tick(10).await;
        h.stop.request();
    });
    assert_eq!(*d.0.borrow(), ["Z:press", "Z:release"]);
}

async fn once(p: Value) -> Vec<String> {
    let (h, d) = host(p);
    let (tx, rx) = mpsc::unbounded_channel();
    tx.send(true).unwrap();
    drop(tx);
    run::listen(h, 0, rx).await;
    d.0.take()
}

#[tokio::test]
async fn long_loop_and_value_ports() {
    let p = project(
        json!([
            {"id":"a","type":"repeatLoopNode","data":{"iterations":50001}},
            {"id":"b","type":"updateVariableNode","data":{"variableName":"n"}},
            {"id":"c","type":"typeNode"}
        ]),
        json!([
            {"source":"a","target":"b","sourceHandle":"body"},
            {"source":"a","target":"c","sourceHandle":"done"},
            {"source":"b","target":"c","sourceHandle":"value:value","targetHandle":"value:text"}
        ]),
    );
    let (h, d) = host(p);
    let (tx, rx) = mpsc::unbounded_channel();
    tx.send(true).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(run::listen(h, 0, rx), async {
            while d.0.borrow().is_empty() {
                tokio::task::yield_now().await;
            }
            drop(tx);
        });
    })
    .await
    .expect("loop should reach its done output");
    assert_eq!(*d.0.borrow(), ["50001"]);
}

#[tokio::test]
async fn stop_during_unbounded_trigger_cycle() {
    let (h, _) = host(project(
        json!([{"id":"a","type":"updateVariableNode","data":{"variableName":"n"}}]),
        json!([{"source":"a","target":"a"}]),
    ));
    let (tx, rx) = mpsc::unbounded_channel();
    tx.send(true).unwrap();
    tokio::join!(h.clone().drive(vec![rx]), async {
        tick(5).await;
        h.stop.request();
    });
}

#[tokio::test]
async fn foreach_condition_continue_break() {
    let p = project(
        json!([
            {"id":"a","type":"forEachLoopNode","data":{"items":[1,2,3,4]}},
            {"id":"item","type":"getVariableNode","data":{"variableName":"item"}},
            {"id":"if","type":"conditionalNode","data":{"conditionExpression":{"operator":"equals","right":{"value":2}}}},
            {"id":"skip","type":"continueLoopNode"},{"id":"exit","type":"breakLoopNode"},
            {"id":"test","type":"conditionalNode","data":{"conditionExpression":{"operator":"equals","right":{"value":4}}}},
            {"id":"out","type":"typeNode"},{"id":"end","type":"typeNode","data":{"text":"end"}}
        ]),
        json!([
            {"source":"a","sourceHandle":"body","target":"if"},
            {"source":"a","sourceHandle":"done","target":"end"},
            {"source":"if","sourceHandle":"true","target":"skip"},
            {"source":"if","sourceHandle":"false","target":"test"},
            {"source":"test","sourceHandle":"true","target":"exit"},
            {"source":"test","sourceHandle":"false","target":"out"},
            {"source":"item","target":"if","targetHandle":"value:left"},
            {"source":"item","target":"test","targetHandle":"value:left"},
            {"source":"item","target":"out","targetHandle":"value:text"}
        ]),
    );
    assert_eq!(once(p).await, ["1", "3", "end"]);
}

#[tokio::test]
async fn submacro_boundaries_and_variable_scope() {
    let mut p = project(
        json!([
            {"id":"a","type":"submacroNode","data":{"definitionId":"child"}},
            {"id":"in","type":"valueNode","data":{"value":"port"}},
            {"id":"out","type":"typeNode"}
        ]),
        json!([
            {"source":"in","target":"a","targetHandle":"value:x"},
            {"source":"a","sourceHandle":"out:exit","target":"out"},
            {"source":"a","sourceHandle":"value:y","target":"out","targetHandle":"value:text"}
        ]),
    );
    p["submacros"] = json!([{
        "id":"child","nodes":[{"id":"set","type":"setVariableNode","data":{"variableName":"n"}}],
        "entryNodeIds":["set"],"valueInputs":[{"id":"x","type":"text"}],
        "boundaryValueInputs":[{"inputId":"x","targetNodeId":"set","targetHandle":"value:value"}],
        "valueOutputBindings":[{"outputId":"y","sourceNodeId":"set","sourceHandle":"value:value"}],
        "boundaryOutputs":[{"outputId":"exit","sourceNodeId":"set"}]
    }]);
    assert_eq!(once(p).await, ["port"]);
}

#[test]
fn existing_saved_projects_compile() {
    for raw in [
        include_str!("../../../samples/shell.mc"),
        include_str!("../../../samples/onenote web change colors macro with submacros.json"),
    ] {
        let project: Project = serde_json::from_str(raw).unwrap();
        assert!(!project.compile().unwrap().bindings.is_empty());
    }
}

#[tokio::test]
async fn while_comparison_and_connected_action_fields() {
    let p = project(
        json!([
            {"id":"a","type":"whileLoopNode","data":{"maxIterations":6}},
            {"id":"v","type":"getVariableNode","data":{"variableName":"index"}},
            {"id":"cmp","type":"compareNode","data":{"conditionExpression":{"operator":"lessThan","right":{"value":2}}}},
            {"id":"move","type":"mouseMoveNode","data":{"y":3,"coordinateMode":"relative"}},
            {"id":"s","type":"scrollMouseNode","data":{"axis":"horizontal","amount":-1}}
        ]),
        json!([
            {"source":"v","target":"cmp","targetHandle":"value:left"},
            {"source":"cmp","target":"a","targetHandle":"value:left"},
            {"source":"a","sourceHandle":"body","target":"move"},
            {"source":"v","target":"move","targetHandle":"value:x"},
            {"source":"a","sourceHandle":"done","target":"s"}
        ]),
    );
    assert_eq!(
        once(p).await,
        ["0,3:relative", "1,3:relative", "horizontal:-1"]
    );
}

#[tokio::test(start_paused = true)]
async fn persistent_values_survive_ticks_and_macro_variables_reset() {
    let mut p = project(
        json!([
            {"id":"a","type":"updateVariableNode","data":{"variableName":"n"}},
            {"id":"b","type":"updateVariableNode","data":{"variableName":"m"}},
            {"id":"print","type":"typeNode"},
            {"id":"second","type":"typeNode"}
        ]),
        json!([
            {"source":"a","target":"b"},
            {"source":"b","target":"print"},
            {"source":"print","target":"second"},
            {"source":"a","target":"print","targetHandle":"value:text"},
            {"source":"b","target":"second","targetHandle":"value:text"}
        ]),
    );
    p["nodes"][4]["data"]["executionMode"] = "hold".into();
    p["variables"] = json!([{"name":"n","scope":"persistent","defaultValue":0},{"name":"m","scope":"macro","defaultValue":0}]);
    let (h, d) = host(p);
    h.store.borrow_mut().values.insert("n".into(), 10.into());
    let (tx, rx) = mpsc::unbounded_channel();
    tx.send(true).unwrap();
    tokio::join!(h.clone().drive(vec![rx]), async {
        tick(400).await;
        h.stop.request();
    });
    assert_eq!(*d.0.borrow(), ["11", "1", "12", "1"]);
}

#[tokio::test(start_paused = true)]
async fn slow_repeats_skip_missed_deadlines() {
    let mut p = clicker("toggle");
    p["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"wait","type":"delayNode","data":{"delay":375}}));
    p["edges"]
        .as_array_mut()
        .unwrap()
        .push(json!({"source":"a","target":"wait"}));
    let (h, d) = host(p);
    let (tx, rx) = mpsc::unbounded_channel();
    tx.send(true).unwrap();
    tokio::join!(h.clone().drive(vec![rx]), async {
        tick(450).await;
        assert_eq!(d.0.borrow().len(), 1);
        tick(100).await;
        assert_eq!(d.0.borrow().len(), 2);
        h.stop.request();
    });
}

#[test]
fn emergency_aliases_are_the_same_native_shortcut() {
    assert_eq!(
        EMERGENCY.parse::<Shortcut>().unwrap().id(),
        "Shift+Control+F12".parse::<Shortcut>().unwrap().id()
    );
}
