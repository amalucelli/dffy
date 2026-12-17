use std::env;
use std::process::ExitCode;

const SERVER: &str = "http://localhost:8080";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["status"] => status(),
        ["reset", key] => reset(key),
        ["usage", key] => usage(key),
        _ => Err("usage: ratectl status | reset <key> | usage <key>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ratectl: {e}");
            ExitCode::FAILURE
        }
    }
}

fn get(path: &str) -> Result<serde_json::Value, String> {
    ureq::get(&format!("{SERVER}{path}"))
        .call()
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())
}

fn status() -> Result<(), String> {
    let body = get("/admin/status")?;
    println!("{} keys limited", body["limited"]);
    Ok(())
}

fn usage(key: &str) -> Result<(), String> {
    let body = get(&format!("/admin/keys/{key}"))?;
    println!("{key}: {} of {} this window", body["used"], body["limit"]);
    Ok(())
}

fn reset(key: &str) -> Result<(), String> {
    ureq::delete(&format!("{SERVER}/admin/keys/{key}"))
        .call()
        .map_err(|e| e.to_string())?;
    println!("reset {key}");
    Ok(())
}
