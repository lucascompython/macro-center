use libmacrocenter::capabilities::desktop_capabilities;

fn main() -> serde_json::Result<()> {
    println!("{}", serde_json::to_string_pretty(&desktop_capabilities())?);
    Ok(())
}
