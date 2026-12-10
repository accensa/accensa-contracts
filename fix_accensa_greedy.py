import re
fpath = "contracts/refund-vault/tests/read_policy_cache_before_init.rs"
with open(fpath, "r") as f:
    content = f.read()

# 贪婪匹配 client.try_refund(...);
pattern = r"client\.try_refund\([^;]+;"
replacement = """client.try_refund(
        &BytesN::from_array(&env, &[1u8; 32]),
        &merchant,
        &100,
        &100,
        &10,
        &None,
        &0,
    );"""

new_content = re.sub(pattern, replacement, content)

if new_content != content:
    with open(fpath, "w") as f:
        f.write(new_content)
    print("[+] Greedy regex replacement successful.")
else:
    print("[-] Replacement failed. Pattern not found.")
