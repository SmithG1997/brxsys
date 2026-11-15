# Writing and scheduling scripts

A script is a folder `/shared/scripts/<name>/` in the shared folder with a `script.yml` and the
files it needs. Each run is a fresh Docker container of its own, started by the `{{package}}`
package. There are no tools to write scripts: write and edit the files with your shared-folder
tools, then use the `{{package}}_*` tools to check, run and schedule them:

| Tool | What it does |
|---|---|
| `{{package}}_list` | The scripts, with their parameters, or what's wrong with each `script.yml`. |
| `{{package}}_run` | Runs one `{name, params?, wait_s?}` and waits (60 s by default, 300 at most); returns its status, exit code and the last 20 KB of output, or its run id if it's still going. |
| `{{package}}_runs` | `{id}`: one run with its output. `{name?, limit?}`: the latest runs. |
| `{{package}}_stop` | Stops a run `{id}`. |
| `{{package}}_schedules`, `{{package}}_schedule`, `{{package}}_schedule_update`, `{{package}}_unschedule` | Cron schedules: list, create, change (also `enabled`), delete. |

Runs started by these tools run as the user you're working for.

## The folder

```
/shared/scripts/hello/
  script.yml     # required
  main.py        # whatever the script needs
  Dockerfile     # only with `build:`
```

The name is the folder's: lowercase `a-z`, `0-9` and `-`, at most 64 characters. Nothing is
stored elsewhere: the folder is read at every run, so an edit counts at once. A folder without a
valid `script.yml` shows up in `{{package}}_list` with its error and can't run.

## script.yml

```yaml
description: Says hello to someone     # optional, for people and for you in the list
image: python:3.12-slim                # an image to pull...
# build: Dockerfile                    # ...or a Dockerfile in the folder to build (not both)
command: ["python", "main.py"]         # a list (run as is), or a string (run with sh -c)
parameters:                            # optional: JSON Schema of the params object
  type: object
  properties:
    who: {type: string}
  required: [who]
timeout_s: 300                         # optional: 300 by default, 1 to 3600
env:                                   # optional: extra env vars (strings, numbers, booleans)
  LOG_LEVEL: info
```

Unknown fields are refused. Only YAML 1.2 booleans count (`true`/`false`; `on`, `off`, `y`, `n`
stay strings).

**How it runs.** `command` is the whole command line: the image's own entrypoint is ignored. The
working directory is the script's folder, `/shared/scripts/<name>`, so relative paths reach its
files. It runs as uid 1000 (not root), with `HOME=/tmp`, at most 1 GB of memory, 2 CPUs and 512
processes, and the network of the package (the system at `BRX_URL`, and the internet). stderr
goes into stdout in order when the image has `/bin/sh`.

## image or build

- **`image`** when an existing image has everything: `python:3.12-slim` for Python with its
  standard library, `alpine` for a shell script with busybox (`sh`, `wget`, `sed`, `awk`; no
  `bash`, `curl` or `git`), `node:24-alpine`, etc. It's pulled the first time.
- **`build`** when the script needs more: dependencies, `curl`, `git`. The run can't install
  them itself (it isn't root, and nothing it installs outside `/shared` outlives the run). The
  Dockerfile is built with the folder as its context, and built again only when a file in the
  folder changes. Don't `COPY` the script's own files into the image: the folder is mounted as
  the working directory anyway, and the dependency layers then stay cached when only the code
  changes. Keep the folder small (no data files or virtualenvs in it; 256 MB at most).

### Python

```yaml
# /shared/scripts/hello/script.yml
description: Says hello
image: python:3.12-slim
command: ["python", "main.py"]
parameters:
  type: object
  properties: {who: {type: string}}
```

```python
# /shared/scripts/hello/main.py
import json, sys
params = json.load(sys.stdin)
print(f"Hello, {params.get('who', 'world')}!")
```

### Python with dependencies

```yaml
build: Dockerfile
command: ["python", "main.py"]
```

```dockerfile
FROM python:3.12-slim
RUN pip install --no-cache-dir requests==2.32.3
# or, faster for many: COPY requirements.txt /tmp/ and
# RUN pip install --no-cache-dir uv && uv pip install --system -r /tmp/requirements.txt
```

### A shell script with git

```yaml
build: Dockerfile
command: ["sh", "run.sh"]
```

```dockerfile
FROM alpine:3
RUN apk add --no-cache git curl jq
```

```sh
# run.sh: works in /tmp, keeps what it needs in /shared
set -eu
cd /tmp && git clone --depth 1 https://github.com/example/repo.git && git -C repo log -1 --oneline
```

## Params

A run's params are a JSON object (`{}` when none are given), at most 64 KB. When `script.yml`
has `parameters`, they're checked against it before the run starts, and a bad one is refused
with the reason. The script gets them as JSON twice: on **stdin**, and in **`SCRIPT_PARAMS`**.

## The environment

| Var | What |
|---|---|
| `BRX_URL` | The brxsys system's address: packages are at `$BRX_URL/pkg/<package>/...`. |
| `BRX_API_KEY` | The `{{package}}` package's token: `Authorization: Bearer $BRX_API_KEY`. Calls with it alone act as the package `{{package}}`. Never print it. |
| `BRX_USER_ID` | The user the run is for (empty when a package started it). |
| `BRX_USERNAME` | Their name, for messages. |
| `SCRIPT_NAME`, `SCRIPT_RUN_ID`, `SCRIPT_PARAMS` | The script, this run's id, the params. |

The script's own `env` can't override these.

**Acting as the user.** Add the header `brxsys-for-user: $BRX_USER_ID` to a call to make it the
user's in the target package, as if they had done it, e.g. so a task the script moves on the
kanban starts that column's automation (a move without a user starts none and flags the task).
Use it whenever the script does something on the user's behalf.

**What isn't reachable.** The vault's private entries and the sandbox's VMs refuse calls made
for a user and calls of packages, so a script can't read the user's private secrets or run
commands in VMs. Give it what it needs another way (e.g. a file in `/shared` the user put
there).

### Example: comment on the kanban's tasks

```sh
#!/bin/sh
# The kanban's API is in the kanban/boards skill. Its package is usually `kanban`.
set -eu
K="$BRX_URL/pkg/kanban/api"
auth="Authorization: Bearer $BRX_API_KEY"
me="brxsys-for-user: $BRX_USER_ID"
task=$(echo "$SCRIPT_PARAMS" | jq -r .task_id)
curl -sf -H "$auth" -H "$me" "$K/tasks?q=report&limit=20" | jq -r '.[] | "#\(.id) \(.title)"'
curl -sf -H "$auth" -H "$me" -H 'Content-Type: application/json' \
  -d '{"body": "Checked by a script."}' "$K/tasks/$task/comments" > /dev/null
```

With `build: Dockerfile` (`FROM alpine:3` + `RUN apk add --no-cache curl jq`), `command: ["sh",
"run.sh"]` and `parameters: {type: object, properties: {task_id: {type: integer}}, required:
[task_id]}`.

## The shared folder

`/shared` is mounted in every run: the same folder you see with the shared-folder tools. A script
can read and write anything there, e.g. read a file the user uploaded or write a report for you
to read afterwards. Its files belong to uid 1000, like everyone else's there. Keep a script's
output files outside its own folder (e.g. `/shared/reports/`) when it uses `build`, or each run
changes the folder and the next one rebuilds the image.

## How a run ends

- **Exit code 0** is `succeeded`; any other is `failed` ("exited with code N").
- **`timed_out`**: it ran longer than `timeout_s` and was killed.
- **`stopped`**: someone stopped it.
- `failed` with no exit code: it never started, e.g. the image couldn't be pulled or built, or
  `script.yml` is broken; the error says why, and the output has the pull or build log.

At most 4 runs go on at once; the others wait as `queued`. A run's output is stdout and stderr
together, of which the last 1 MB is kept (the tools show the last 20 KB). Runs are kept for 30
days, and each script's last 50 longer. Print what you'd want to know when a run fails; don't
print secrets.

## Testing a script

1. Write the folder, then `{{package}}_list`: the script must be there without an `error`.
2. `{{package}}_run` with `params` and a `wait_s` long enough (the first run pulls or builds the
   image, which can take a minute or more). Read the status and output.
3. If it's still running, `{{package}}_runs {"id": ...}` later, or `{{package}}_stop`.
4. Fix, and run again until it does what it should, before scheduling it.

## Scheduling

`{{package}}_schedule {"name": "hello", "cron": "0 * * * *", "timezone": "Europe/Budapest",
"params": {...}, "note": "why"}` runs it on a cron expression of 5 fields (minute, hour, day of
month, month, day of week), read in the time zone (UTC by default):

| Cron | When |
|---|---|
| `0 * * * *` | every hour, on the hour |
| `*/15 * * * *` | every 15 minutes |
| `30 9 * * *` | every day at 9:30 |
| `0 9 * * 1-5` | weekdays at 9:00 |
| `0 0 1 * *` | the first of every month at midnight |

- The params are checked when the schedule is made; its runs run as the user who made it.
- A time that comes while the schedule's last run is still going on is skipped, and times missed
  while the package was down aren't made up.
- `{{package}}_schedules` shows each one's next time and last run: check that it's what you
  meant. `{{package}}_schedule_update {"id": ..., "enabled": false}` pauses one (or changes its
  cron, time zone, params, note or script); `{{package}}_unschedule {"id": ...}` deletes it (its
  runs stay).
- If its script is deleted or changed so the params no longer fit, its runs fail with the reason
  and the schedule stays: fix the script or the schedule.

## As a step of a kanban automation

Using a script as a step of a kanban pipeline comes later; until then, a script can call the
kanban's API as above.
