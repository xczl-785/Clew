---
name: github-workflow
description: Investigate GitHub repositories, review pull requests, triage issues and CI failures, or publish changes.
---

# GitHub workflow

Use the owner and repository the user named. For work on the current checkout, check the local remote, branch and working tree first. Verify the pull request's base and head repositories when a fork is involved.

- Prefer enabled GitHub plugin tools for repository metadata, issues, pull requests, reviews and comments. Read the relevant changes and discussion before proposing edits.
- Use local git for working tree changes, diffs, branches, commits and pushes.
- Use gh for tasks the plugin does not cover well, such as identifying the current branch's pull request or inspecting GitHub Actions logs. For CI failures, identify the failing run and job for the relevant commit before diagnosing the logs.

The plugin and gh sign in independently. Check gh auth status only when needed. Never request credentials in chat, print tokens or transfer credentials between tools. When switching channels for a write, verify the target and acting account. Resolve ambiguous identities before writing.

An investigation request grants no permission to publish changes. Respect the active approval policy for each action. Never switch channels to bypass a denial or retry an uncertain write. If access is unavailable, use available local evidence and explain what remains unverified.
