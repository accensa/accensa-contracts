import re
import glob

test_files = glob.glob("contracts/state-channel/src/*test*.rs")
for fpath in test_files:
    with open(fpath, "r") as f:
        content = f.read()
    
    # 完美处理带或不带 crate:: 的 DataKey::Bounty 替换
    content = re.sub(r'\.instance\(\)\s*\.\s*get\(\s*&(crate::)?DataKey::Bounty', r'.persistent().get(&\g<1>DataKey::Bounty', content)
    content = re.sub(r'\.instance\(\)\s*\.\s*set\(\s*&(crate::)?DataKey::Bounty', r'.persistent().set(&\g<1>DataKey::Bounty', content)
    
    with open(fpath, "w") as f:
        f.write(content)
print("[+] Applied ultimate patch to all test files.")
