import subprocess
import re

# Fix any leftovers
import glob
for f in glob.glob("contracts/state-channel/src/*test*.rs"):
    with open(f, "r") as file:
        c = file.read()
    c = re.sub(r'\.instance\(\)\s*\.\s*get\(\s*&(crate::)?DataKey::Bounty', r'.persistent().get(&\1DataKey::Bounty', c)
    c = re.sub(r'\.instance\(\)\s*\.\s*set\(\s*&(crate::)?DataKey::Bounty', r'.persistent().set(&\1DataKey::Bounty', c)
    with open(f, "w") as file:
        file.write(c)

code = """
#[test]
fn debug_storage_location() {
    let s = setup();
    let contract = s.client.address.clone();
    let channel_id = s.open(1_000, 100);
    let res = s.client.try_set_watchtower_bounty(&channel_id, &1_000);
    std::println!("DEBUG_RESULT -> {:?}", res);
    
    s.env.as_contract(&contract, || {
        let k = crate::DataKey::Bounty(channel_id);
        let inst = s.env.storage().instance().has(&k);
        let pers = s.env.storage().persistent().has(&k);
        let temp = s.env.storage().temporary().has(&k);
        std::println!("DEBUG_STORAGE -> inst: {}, pers: {}, temp: {}", inst, pers, temp);
        
        let val: Option<crate::watchtower::WatchtowerBounty> = s.env.storage().persistent().get(&k);
        std::println!("DEBUG_VAL -> {:?}", val.is_some());
    });
    panic!("FORCE_FAIL_TO_SEE_OUTPUT");
}
"""

with open("contracts/state-channel/src/watchtower_test.rs", "a") as f:
    f.write(code)

print("[+] Running cargo test...")
res = subprocess.run(
    ["cargo", "test", "-p", "state-channel", "--lib", "watchtower_test::debug_storage_location", "--", "--nocapture"],
    capture_output=True, text=True
)

with open("debug_out3.txt", "w") as f:
    f.write(res.stdout)
    f.write(res.stderr)

subprocess.run(["git", "checkout", "contracts/state-channel/src/watchtower_test.rs"])
