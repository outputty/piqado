---
name: questions
description: "How to ask the user with piqado's ask tool and handle the answers: one call per question with its own example, sections that unblock work, follow-ups, dropping and recording answers, and the summary page's ticket cards. Use before asking the user anything in a session that has the ask tool."
---

# questions

Put every question to the user with `ask`, never as text in a reply: the user answers in the `piqado` board, and the session keeps working while they do.

Ask each question with its own `ask` call; the tool returns its code (`Q1`, and `Q1a` for a follow-up with `parent: "Q1"`). Fill the call in this shape:

```text
question  <the question, one idea>
example   <its own end-to-end example, as the user would write it, and its output>
options   [{ label: "<pick>", detail: "<what it changes and costs, its before/after>" }, …]
section   <the piece of work its answer unblocks, such as Export>
preamble  <with a section's first question: what is being built, what is settled, why these questions>
parent    <the code it follows, for a follow-up>
blocking  true only when the next step cannot start without the answer
```

- Give each question its own example; a shared example above several questions answers none of them.
- Examples must run standalone in an empty folder (no relative imports like `./foo`).
- Put your recommendation first among the options, and say why in its detail.
- Leave out an Other option: the user answers in their own words.
- Group questions into sections that each unblock one piece of work, so a finished section can start while the user answers the rest.
- When a final answer arrives, check it against the facts and the project's principles: take it or send it back with `reopen_question` and why.
- When a new question replaces an earlier one, drop the earlier one with `drop_question` and why, so it holds back no answers in its tree; when the user gives an answer in the conversation, record it with `answer_question`.
- Keep the summary current with `write_summary`: one card per ticket, each with its problem, solution and end state, then either an architecture overview or the code before and after, and its `url` once filed.
- Rewrite open questions with `revise_question` and section preambles with `revise_section` as clarifications land, and inspect board state with `list_questions`.
