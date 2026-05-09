---
name: git-push
description: Push local commits to the remote GitHub repository. Use this skill whenever the user says "推送", "push", "推到远程", "上传到 GitHub".
---

# Git Push with Change Summary

Before every push, summarize what changed and let the user confirm.

## Process

### Step 1: Check uncommitted changes

```bash
git status --short
```

If uncommitted: ask "有未提交的改动，要一起提交吗？" If yes, ask for message, `git add -A && git commit -m "..."`.

### Step 2: Generate push summary

```bash
git fetch origin 2>&1
```

Check commits ahead:

```bash
git log origin/main..HEAD --oneline 2>&1
```

If empty → "已经是最新的，没有需要推送的内容" and stop.

If has commits, for each commit show:

```bash
git diff --stat origin/main..HEAD
git log origin/main..HEAD --format="%h %s"
```

Then summarize in human language:

- **改动范围**：修改了哪些文件/模块
- **功能影响**：新增了什么、修复了什么、是否影响已有功能
- **风险提示**：是否涉及 API 变更、数据库 schema 变更、配置文件变更

### Step 3: Ask confirmation

Present the summary and ask: "确认推送以上变更？"

### Step 4: Push

```bash
git push 2>&1
```

### Step 5: Report

Show pushed branch, remote URL, and commit range.
