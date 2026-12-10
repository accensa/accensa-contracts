import re
import glob

test_files = glob.glob("contracts/state-channel/src/*test*.rs")
for fpath in test_files:
    with open(fpath, "r") as f:
        content = f.read()
    
    # 使用 \s* 匹配任意空白和换行，彻底锁定跨行的 instance().get/set
    content = re.sub(
        r'\.instance\(\)\s*\.\s*get\(\s*&DataKey::Bounty',
        r'.persistent().get(&DataKey::Bounty',
        content
    )
    content = re.sub(
        r'\.instance\(\)\s*\.\s*set\(\s*&DataKey::Bounty',
        r'.persistent().set(&DataKey::Bounty',
        content
    )
    
    with open(fpath, "w") as f:
        f.write(content)
