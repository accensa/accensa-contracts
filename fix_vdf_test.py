import re
fpath = "contracts/refund-policy-vdf/tests/verify_vdf_divisor_test.rs"
with open(fpath, "r") as f:
    content = f.read()

# 移除 payment_amount 和 recipient 字段初始化
content = re.sub(r"payment_amount:\s*\d+,?\s*", "", content)
content = re.sub(r"recipient:\s*soroban_sdk::Address::generate\(&env\),?\s*", "", content)

with open(fpath, "w") as f:
    f.write(content)
print("[+] Removed deprecated fields from PolicyContext initialization.")
