import glob

test_files = glob.glob("contracts/state-channel/src/*test*.rs")
for fpath in test_files:
    with open(fpath, "r") as f:
        content = f.read()
    
    content = content.replace(".instance().get(&DataKey::Bounty", ".persistent().get(&DataKey::Bounty")
    content = content.replace(".instance().set(&DataKey::Bounty", ".persistent().set(&DataKey::Bounty")
    content = content.replace(".instance().set(\n            &DataKey::Bounty", ".persistent().set(\n            &DataKey::Bounty")
    content = content.replace(".instance().set(\n        &DataKey::Bounty", ".persistent().set(\n        &DataKey::Bounty")
    
    with open(fpath, "w") as f:
        f.write(content)
