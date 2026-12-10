import re
fpath = "contracts/refund-policy-vdf/tests/verify_vdf_divisor_test.rs"
with open(fpath, "r") as f:
    content = f.read()

content = re.sub(
    r"let ctx = PolicyContext \{[\s\S]*?\};",
    "let ctx = PolicyContext {\n        current_ledger: 10,\n        timestamp: 12345,\n    };",
    content
)
with open(fpath, "w") as f:
    f.write(content)
print("[+] Replaced PolicyContext initialization.")
