use std::env;
use std::process::ExitCode;

const SERVER: &str = "http://localhost:8080";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["status"] => status(),
        ["reset", key] => reset(key),
        _ => Err("usage: ratectl status | reset <key>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ratectl: {e}");
            ExitCode::FAILURE
        }
    }
}

fn status() -> Result<(), String> {
    let body: serde_json::Value = ureq::get(&format!("{SERVER}/admin/status"))
        .call()
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())?;
    println!("{} keys limited", body["limited"]);
    Ok(())
}

fn reset(key: &str) -> Result<(), String> {
    ureq::delete(&format!("{SERVER}/admin/keys/{key}"))
        .call()
        .map_err(|e| e.to_string())?;
    println!("reset {key}");
    Ok(())
}
