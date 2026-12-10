import subprocess

code = """
#[test]
fn debug_set_bounty_result() {
    let s = setup();
    let contract = s.client.address.clone();
    let channel_id = s.open(1_000, 100);
    
    // 捕获 set_watchtower_bounty 的返回值
    let res = s.client.try_set_watchtower_bounty(&channel_id, &1_000);
    std::println!("DEBUG_RESULT -> {:?}", res);
    
    panic!("FORCE_FAIL_TO_SEE_OUTPUT2");
}
"""

with open("contracts/state-channel/src/watchtower_test.rs", "a") as f:
    f.write(code)

print("[+] Running cargo test for debug_set_bounty_result...")
res = subprocess.run(
    ["cargo", "test", "-p", "state-channel", "--lib", "watchtower_test::debug_set_bounty_result", "--", "--nocapture"],
    capture_output=True, text=True
)

with open("debug_out2.txt", "w") as f:
    f.write(res.stdout)
    f.write(res.stderr)

subprocess.run(["git", "checkout", "contracts/state-channel/src/watchtower_test.rs"])
