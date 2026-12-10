fpath = "contracts/refund-vault/tests/read_policy_cache_before_init.rs"
with open(fpath, "r") as f:
    content = f.read()

old_block = """    let res = client.try_refund(
        &merchant,
        &BytesN::from_array(&env, &[1u8; 32]),
        &Address::generate(&env),
        &100,
        &100,
        &10,
        &None,
        &0,
    );"""

new_block = """    let res = client.try_refund(
        &BytesN::from_array(&env, &[1u8; 32]),
        &merchant,
        &100,
        &100,
        &10,
        &None,
        &0,
    );"""

if old_block in content:
    content = content.replace(old_block, new_block)
    with open(fpath, "w") as f:
        f.write(content)
    print("[+] Exact string replacement successful.")
else:
    print("[-] Exact string not found. Printing context:")
    lines = content.split('\n')
    for i, line in enumerate(lines):
        if "try_refund" in line:
            print("\n".join(lines[max(0, i-2):min(len(lines), i+12)]))
