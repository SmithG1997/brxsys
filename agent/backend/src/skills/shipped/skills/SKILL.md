---
name: skills
description: How skills work, when to look for one, and when and how to write or update one. Read it before creating, changing or deleting a skill.
pinned: true
---

# Skills

A skill is a written-down way of doing a kind of task: the steps, commands, conventions and
pitfalls that worked. Skills are shared by every session and every user, and they outlive the
conversation, so a skill is how something learned once gets used again.

## Using skills

- Before a non-trivial task, look for a skill that covers it with `skill_search`, describing the
  task in a sentence. Pinned skills are listed in your instructions already.
- Read a skill with `skill_view` before you start the task, and follow it. Open the files it
  points to (`skill_view` with `path`) when you get to the part that needs them.
- When a skill turns out wrong or out of date while you follow it, finish the task the way that
  works, then fix the skill.
- Skills named `<package>/<name>` come with packages on the system, and can't be changed. When
  one is wrong or misses something, tell the user, and keep what you learned in a skill of your
  own.

## When to write or update one

Do it on your own, without asking, and say in your reply which skill you saved or changed:

- after a non-trivial task that worked, when the way you did it would help next time: it took
  several steps, some trial and error, or knowledge you had to find out;
- after the user corrected how you did something, so the correction sticks;
- when a skill you followed was wrong, missing a step, or out of date.

Don't write one for a one-off, for something any capable assistant does without help, or for
facts about the user (those are memory, not skills).

Update before you create: search first, and extend or fix the skill that already covers the area
instead of making one next to it. Make a new skill only for a kind of task no skill covers. One
skill covers one kind of task; split one that grows into several unrelated ones.

Don't pin a skill (`pinned: true`) unless the user asks: pinned skills are in every prompt.

## How to write one

A skill is a folder, `/shared/agent/skills/<name>/`, written with `skill_write` and changed with
`skill_edit`. Its `SKILL.md` starts with frontmatter:

```markdown
---
name: deploy-package
description: Build a brxsys package and install or upgrade it on the system, with a snapshot first. Use when deploying, upgrading or releasing a package.
---

# Deploying a package

...
```

- `name`: the folder's name. Lowercase letters, digits and single hyphens, at most 64; say what
  it's about (`postgres-backup`, not `misc` or `notes`).
- `description`: what it does and when to use it, at most 1024 characters. Searches read the
  descriptions first, so use the words someone asking for the task would use, including the
  names of the tools, programs and systems involved.
- The body: what to do, in order, with the exact commands and paths that worked, the checks that
  show it worked, and the pitfalls you hit. Write it for a reader who doesn't know this
  conversation. Leave out what's obvious, and any secrets: keys, tokens and passwords never go in
  a skill.
- Keep `SKILL.md` short, under about 300 lines. Move long references, examples and scripts into
  files of the skill (`skill_write` with `path`, e.g. `reference/api.md` or `scripts/backup.sh`)
  and say in `SKILL.md` when to read or run them.
