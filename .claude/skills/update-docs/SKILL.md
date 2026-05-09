---
name: update-docs
description: Update project documentation (README.md and .claude/CLAUDE.md) after implementing new features or CLI commands. Use this skill whenever the user says "更新文档", "update docs", asks to sync documentation, or after completing a feature implementation that added new commands, modules, or API endpoints.
---

# Update Project Documentation

## Overview

This skill ensures README.md and CLAUDE.md stay in sync with the actual codebase. After any feature work, run this to update both documents.

## Process

### Step 1: Scan the codebase for current state

Read these files and extract key information:

**CLI subcommands** — read `src/main.rs`, find the `Command` enum variants (each variant is a subcommand with its doc comment):

```bash
grep -A3 "/// " src/main.rs | head -60
```

**API routes** — read `src/web.rs`, find all `.route()` calls:

```bash
grep "\.route" src/web.rs
```

**Module list** — read `src/lib.rs` for `pub mod` declarations and data subdirectories:

```bash
grep "pub mod" src/lib.rs
ls src/data/
```

**Environment variables** — read `src/config.rs` for env var names mentioned in `env::var()` calls:

```bash
grep "env::var" src/config.rs
```

### Step 2: Compare with README.md

Read the current `README.md`. Check for gaps:

- Does the "快速开始 → 运行" section list every CLI subcommand found in Step 1?
- Does the "项目结构" tree include every source file found in Step 1?
- Does the environment variable table cover all vars found in Step 1?
- Does the "功能概览" section cover all major features?

### Step 3: Update README.md

Follow these rules:
- **Preserve existing format** — match the exact table format, code block style, and section hierarchy already in the file
- **Add missing commands** to the usage section with one example each
- **Add missing files** to the project structure tree, sorted alphabetically within their directory
- **Add missing env vars** to the config table
- **Add new feature sections** if the feature is substantial (like `stock recommend`), following the same subsection pattern as existing ones (### 小标题 + 简短描述)
- **Do not remove** anything unless it's factually wrong
- **Keep descriptions terse** — one sentence per bullet, same style as existing content

### Step 4: Update .claude/CLAUDE.md

Follow these rules:
- **关键命令** section: add any new CLI subcommands with one usage example each
- **项目结构**: add new source files to the tree, sorted
- **环境变量**: add new env vars
- **架构要点**: add one-line notes for new architecture patterns (e.g., "板块数据通过 EastMoney → Tushare fallback 获取")

Keep the file compact — CLAUDE.md is loaded into context on every session.

### Step 5: Verify

After editing, run `wc -l README.md` and `wc -l .claude/CLAUDE.md` to confirm no content was lost (line count should increase or stay ~same, never drop significantly).

## Important

- Never remove existing content unless it's demonstrably wrong
- Match existing formatting exactly (table alignment, code block language tags, section heading levels)
- README.md is user-facing — use clear, non-technical Chinese
- CLAUDE.md is AI-facing — use concise, technical notes
