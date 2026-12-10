import re
fpath = "contracts/refund-vault/tests/read_policy_cache_before_init.rs"
with open(fpath, "r") as f:
    content = f.read()

# Safe regex replacement using capture groups
pattern = r"(client\.try_refund\(\s*)&merchant,\s*(&BytesN::from_array\(&env, &\[1u8; 32\]\),)\s*&Address::generate\(&env\),\s*(&100,\s*&100,\s*&10,\s*&None,\s*&0,?\s*\))"
replacement = r"\1\2\n        &merchant,\n        \3"

new_content = re.sub(pattern, replacement, content)

if new_content != content:
    with open(fpath, "w") as f:
        f.write(new_content)
    print("[+] Regex replacement successful.")
else:
    print("[-] Regex failed. Showing lines:")
    lines = content.split('\n')
    for i, line in enumerate(lines):
        if "try_refund" in line:
            print("\n".join(lines[max(0, i-2):min(len(lines), i+12)]))
