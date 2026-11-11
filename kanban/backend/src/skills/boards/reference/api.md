# Kanban API reference

All paths are under `$BRX_URL/pkg/{{package}}/api`. In a `PATCH`, leave out a field to keep it as
it is. A field marked "nullable" takes `null` to clear it.

## Folders and boards

| Call | Body / query | Notes |
|---|---|---|
| `GET /tree` | | Folders (`parent_id`) and boards (`folder_id`). |
| `POST /folders` | `name`, `parent_id`? | |
| `PATCH /folders/<id>` | `name`?, `parent_id`? (nullable) | |
| `DELETE /folders/<id>` | | Its folders and boards move up a level. |
| `POST /boards` | `name`, `folder_id`?, `description`?, `color`?, `columns`? | `columns` is `[{"name", "done"?}]`. The default is To do, In progress and Done. |
| `GET /boards/<id>` | | The board, `columns`, `types` and `tasks`. |
| `PATCH /boards/<id>` | `name`?, `description`?, `color`?, `folder_id`? (nullable) | |
| `DELETE /boards/<id>` | | Deletes everything on it. |

The colours (of boards, task types and agent steps) are `accent`, `blue`, `peach`, `green`,
`rose` and `neutral`.

## Columns

| Call | Body | Notes |
|---|---|---|
| `POST /boards/<id>/columns` | `name`, `done`? | Added at the end. A `done` column closes the tasks in it. |
| `PATCH /columns/<id>` | `name`?, `done`? | |
| `POST /columns/<id>/move` | `index` | Position among the board's columns, 0 for the first. |
| `DELETE /columns/<id>` | | Only an empty column, and a board keeps at least one. |

## Task types (per board)

| Call | Body | Notes |
|---|---|---|
| `GET /boards/<id>/task-types` | | |
| `POST /boards/<id>/task-types` | `name`, `color`, `icon` | The icons are `diamond`, `book`, `check`, `bug`, `wrench`, `flag`, `star`, `zap`, `layers` and `file`. |
| `PATCH /task-types/<id>` | `name`?, `color`?, `icon`? | |
| `DELETE /task-types/<id>` | | Only when no task has the type, and a board keeps at least one. |

## Tasks

| Call | Body / query | Notes |
|---|---|---|
| `GET /tasks` | `q` (text or `#12`), `limit` (1–100, default 20) | Short references: id, title, type, board, column, `done`, `waiting_on`. |
| `POST /tasks` | `board_id`, `title`, `description`?, `column_id`?, `type_id`?, `parent_id`? | |
| `GET /tasks/<id>` | | Full detail. See the `boards` skill. |
| `PATCH /tasks/<id>` | `title`?, `description`?, `type_id`?, `parent_id`? (nullable) | |
| `POST /tasks/<id>/move` | `column_id`, `index` | Can start an automation (see the `pipelines` skill). |
| `DELETE /tasks/<id>` | | With its comments and files. Its subtasks stay, as tasks of their own. |
| `POST /tasks/<id>/dependencies` | `depends_on` | The task waits on that one. |
| `DELETE /tasks/<id>/dependencies/<other>` | | |
| `DELETE /tasks/<id>/flag` | | Clears an automation's flag. |

## Comments and files

| Call | Body | Notes |
|---|---|---|
| `POST /tasks/<id>/comments` | `body` (Markdown) | |
| `PATCH /comments/<id>` | `body` | Only your own. |
| `DELETE /comments/<id>` | | Only your own. |
| `POST /tasks/<id>/attachments?filename=<name>` | The file's raw bytes, with its `Content-Type` | E.g. `curl --data-binary @shot.png -H 'Content-Type: image/png'`. Link it in Markdown as `api/attachments/<id>`. |
| `GET /attachments/<id>` | | Downloads the file. |
| `DELETE /attachments/<id>` | | |

## History

`GET /events?board_id=&task_id=&limit=` (limit 1–500, default 50) returns events, newest first:
`kind` (e.g. `task.moved`, `run.started`), `summary`, `data`, `actor` and `at`.

## Settings: the agent limits

`GET /settings` and `PATCH /settings` with any of `max_agents`, `max_agents_per_board` and
`max_agents_per_task`. These cap how many automation steps run at once; `null` means no limit.
Steps over a limit wait in a queue.

## Automations

Pipelines and runs (`/boards/<id>/pipelines`, `/columns/<id>/pipeline`, `/tasks/<id>/runs`,
`/runs/<id>` and `/runs/<id>/stop`) are covered in the `{{package}}/pipelines` skill.
