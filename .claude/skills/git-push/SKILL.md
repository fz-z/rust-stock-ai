---
name: git-push
description: Push local commits to the remote GitHub repository. Use this skill whenever the user says "推送", "push", "推到远程", "上传到 GitHub", or after completing a set of changes and wanting to sync to remote.
---

# Git Push to Remote

Push local commits to GitHub in one step.

## Process

### Step 1: Check current state

```bash
git status --short && echo "---" && git log --oneline -3 && echo "---" && git remote -v
```

If there are uncommitted changes, ask the user: "有未提交的改动，要一起提交吗？" 

If yes, ask for a commit message, then:
```bash
git add -A
git commit -m "<message>"
```

If no, proceed with push only.

### Step 2: Push

```bash
git push 2>&1
```

### Step 3: Report

Show the result — branch name, remote URL, and list of commits pushed.
