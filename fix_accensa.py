import re
fpath = "contracts/refund-vault/tests/read_policy_cache_before_init.rs"
with open(fpath, "r") as f:
    content = f.read()

calls = re.findall(r"client\.try_refund\([\s\S]*?\);", content)
print(f"Found {len(calls)} try_refund calls.")

for call in calls:
    if "&Address::generate(&env)" in call:
        new_call = re.sub(
            r"&merchant,\s*&BytesN::from_array\(&env, &\[1u8; 32\]\),\s*&Address::generate\(&env\),",
            "&BytesN::from_array(&env, &[1u8; 32]),\n        &merchant,",
            call
        )
        content = content.replace(call, new_call)

with open(fpath, "w") as f:
    f.write(content)
