# Shelfmark repository rules

- **Always delegate every task in this repository to a subagent** using the `subagent` tool. This includes code changes, file edits, searches, builds, tests, and shell commands. Do not perform repository work directly in the main session.
- Give the subagent complete context: goal, relevant paths, constraints, and how to verify the result.
- Review the subagent's result before reporting back to the user. If work is incomplete or wrong, send follow-up instructions to the same subagent session.
- Main-session exceptions only: answering questions that need no repository access, and asking the user for clarification.
