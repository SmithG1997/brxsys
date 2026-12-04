# Push notifications to the user's phone

The system sends notifications to the devices a user turned them on for (Settings →
Notifications), with `POST /api/notifications`. There's no tool for it: call it with curl from a
VM or a script.

## When to notify

- The user asked to be told: "ping me when it's done", "let me know if it fails".
- A long job finished or failed while they're probably away: a build, a deploy, a long run of
  yours, a script.
- Something needs their input and won't go on without it (a decision, an approval, a login).

Not for routine replies, every step of a job, or anything the user is watching live in the chat:
they see that already. One notification per thing that happened, not a stream of them.

## What to send

- **`title`** (required, at most 200 characters): short, saying what happened. "Backup done",
  "Deploy of #42 failed", "Need your OK to delete 3 VMs".
- **`body`** (optional, at most 2000): a sentence or two of detail: the result, the error, what
  you need from them.
- **`url`** (optional, at most 500): where to look, a path on the system:
  - this agent session: `/pages/{{package}}/#<session id>` (your session's id is in your
    instructions);
  - a kanban task: `/pages/kanban/#/board/<board id>/task/<task id>`;
  - another package's page: `/pages/<package>/`.
- **`tag`** (optional, at most 100): a notification with the same tag replaces the earlier one on
  the device, e.g. `backup` for a job's progress.
- **`user`**: the recipient's username. From a VM it's required: the VM's `BRX_API_KEY` is the
  sandbox's token, with no user of its own. The user you work for is named in your instructions
  ("You're working for the user `<username>`"). Notify only them, unless they ask for someone
  else.

## How, from a VM

```sh
curl -sS -w '\n%{http_code}\n' -H "Authorization: Bearer $BRX_API_KEY" \
  -H 'Content-Type: application/json' \
  -d '{"user":"<username>","title":"Backup done","body":"42 GB in 18 minutes.","url":"/pages/{{package}}/#<session id>"}' \
  "$BRX_URL/api/notifications"
```

Build the JSON with `jq -n --arg title "$title" ...` when the text comes from a variable, so
quotes in it don't break it. Never print `$BRX_API_KEY`.

## The answers

- **200** `{"delivered": n, "failed": m}`: sent to `n` devices; `m` couldn't be reached (devices
  the push service says are gone are dropped, others are tried again next time).
  - **`delivered: 0` and `failed: 0`**: the user has no device registered, so nobody saw it. Tell
    them in your reply to turn notifications on in Settings → Notifications on their phone (or any
    browser), and don't keep sending.
- **400**: the body is wrong: no `title`, a field too long, the whole too large for one push, or
  no `user` from a call without one (`no user: pass "user"`). The answer says which.
- **401**: the key is missing or wrong.
- **404**: no user with that username. Check the spelling against your instructions.
- **429**: more than 30 notifications a minute to that user. Wait, and send fewer: one summary
  instead of one per item.

## In scripts

A script (see the scripts skill) gets the user it runs for in `BRX_USERNAME`: the user who
started the run or set up its schedule, also when an agent set it up for them. Pass it as `user`.
`BRX_USERNAME` is empty when a package started the run: then there's nobody to notify.

```sh
#!/bin/sh
# /shared/scripts/nightly-backup/run.sh, with `build: Dockerfile` (`FROM alpine:3` +
# `RUN apk add --no-cache curl jq`) and `command: ["sh", "run.sh"]` in script.yml.
set -u
notify() { # title, body
  [ -n "${BRX_USERNAME:-}" ] || return 0
  jq -n --arg user "$BRX_USERNAME" --arg title "$1" --arg body "$2" \
    '{user: $user, title: $title, body: $body}' |
    curl -sf -H "Authorization: Bearer $BRX_API_KEY" -H 'Content-Type: application/json' \
      -d @- "$BRX_URL/api/notifications" > /dev/null ||
    echo "couldn't send the notification" >&2
}

if tar czf /shared/backups/notes.tgz /shared/notes 2> /tmp/err; then
  notify "Backup done" "notes.tgz is in /shared/backups."
else
  notify "Backup failed" "$(head -c 500 /tmp/err)"
  exit 1
fi
```
