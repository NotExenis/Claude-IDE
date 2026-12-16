//! Reads the real usage through `claude -p /usage`. Needs a signed-in `claude`; run with
//! `cargo test -p agents --test claude_usage_live -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "needs a signed-in claude CLI"]
async fn reads_account_usage() {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".claude")))
        .expect("a config dir");
    let r = agents::claude::fetch_usage(&dir).await.unwrap();
    println!("{r:?}");
    assert!(r.session_percent.is_some() && r.week_percent.is_some());
}
