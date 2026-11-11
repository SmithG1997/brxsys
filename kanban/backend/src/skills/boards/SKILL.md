# The kanban over HTTP

The kanban is a shared board of folders, boards, columns and tasks. Use its HTTP API with `curl`
from a sandbox VM: every shell there has `BRX_URL` and `BRX_API_KEY`. Never print the key.

```sh
K="$BRX_URL/pkg/{{package}}/api"
A="Authorization: Bearer $BRX_API_KEY"
J="Content-Type: application/json"
curl -s -H "$A" "$K/tree"
```

Calls from a VM act as the package `sandbox`, and the board's history shows "sandbox" as who
did them. Bodies are JSON. Errors come back as `{"error": "..."}`, with 400 for bad input, 404
for something that's missing, and 409 when the state doesn't allow it (for example, deleting a
column that still has tasks). The error text says what to fix.

## Finding things

1. `GET $K/tree` lists the folders and boards, with their ids.
2. `GET $K/boards/<id>` returns a board with its `columns` (ids, names, `done`), `types`, and
   `tasks` (cards, by column and position).
3. `GET $K/tasks?q=<text or #id>&limit=20` searches titles across boards. Done tasks come last.
4. `GET $K/tasks/<id>` returns everything about a task: its description (Markdown), column and
   board, type, parent, `subtasks`, `depends_on` and `blocks`, `comments`, `attachments` and
   `flag` (why an automation flagged it, or null).
5. `GET $K/events?task_id=<id>` (or `board_id=`, `limit=` up to 500) shows who did what, newest
   first.

Pipe long answers through `python3 -m json.tool`, or pick out fields, instead of reading raw
JSON.

## Changing things

- Create a task: `POST $K/tasks` with `{"board_id": 1, "title": "...", "description": "..."}`.
  Optional: `column_id` (default: the first column), `type_id`, and `parent_id` for a subtask.
- Edit a task: `PATCH $K/tasks/<id>` with any of `title`, `description`, `type_id` and
  `parent_id` (null makes it a task of its own again).
- Move a task: `POST $K/tasks/<id>/move` with `{"column_id": 3, "index": 0}`. Index 0 is the
  top, and an index past the end puts it at the bottom. A column on another board moves the task
  to that board.
- Comment: `POST $K/tasks/<id>/comments` with `{"body": "..."}`. The body is Markdown.

The full list (boards, columns, types, folders, dependencies, attachments and settings) is in
`reference/api.md`; read it before doing anything else.

## Watch out

- **Moving a task starts automations.** A task that enters a column with a pipeline starts a
  run of agent sessions. A move into a done column deletes the task's automation sessions. See
  the `{{package}}/pipelines` skill.
- **Deletes are final.** Deleting a board deletes its tasks, comments and files. Deleting a task
  deletes its comments and files. Ask the user before deleting anything you didn't create.
- **The boards are the team's.** To try something out, make a board of your own, e.g.
  `POST $K/boards` with `{"name": "test-<something>"}`, and delete it when you're done. Never test
  on boards people work on.
- You can only edit or delete your own comments, which here means the `sandbox` package's.
