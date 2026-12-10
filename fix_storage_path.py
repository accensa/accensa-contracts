import glob
for f in glob.glob("contracts/state-channel/src/*test*.rs"):
    with open(f, "r") as file:
        c = file.read()
    c = c.replace("crate::storage::DataKey::Bounty", "crate::DataKey::Bounty")
    with open(f, "w") as file:
        file.write(c)
