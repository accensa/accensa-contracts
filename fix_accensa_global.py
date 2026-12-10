import re
fpath = "contracts/refund-vault/tests/read_policy_cache_before_init.rs"
with open(fpath, "r") as f:
    content = f.read()

# 全局正则替换：将 8 参数的 try_refund 替换为 7 参数
pattern = r"(client\.try_refund\(\s*)&merchant,\s*(&BytesN::from_array\(&env, &\[1u8; 32\]\),)\s*&Address::generate\(&env\),\s*(&100,\s*&100,\s*&10,\s*&None,\s*&0,?\s*\))"
replacement = r"\1\2\n        &merchant,\n        \3"

new_content = re.sub(pattern, replacement, content)

if new_content != content:
    with open(fpath, "w") as f:
        f.write(new_content)
    print(f"[+] Global regex replacement successful. Replacements made.")
else:
    print("[-] Global regex failed to find any matches.")
