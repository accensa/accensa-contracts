import re
import glob

test_files = glob.glob("contracts/state-channel/src/*test*.rs")
for fpath in test_files:
    with open(fpath, "r") as f:
        content = f.read()
    
    # 匹配带或不带 crate:: 的 DataKey::Bounty
    content = re.sub(
        r'\.instance\(\)\s*\.\s*get\(\s*&(?:crate::)?DataKey::Bounty',
        r'.persistent().get(&crate::storage::DataKey::Bounty',
        content
    )
    content = re.sub(
        r'\.instance\(\)\s*\.\s*set\(\s*&(?:crate::)?DataKey::Bounty',
        r'.persistent().set(&crate::storage::DataKey::Bounty',
        content
    )
    
    with open(fpath, "w") as f:
        f.write(content)
print("[+] Ultimate patch applied to all test files.")
