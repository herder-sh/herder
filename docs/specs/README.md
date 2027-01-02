# herder roadmap and specs

Use these specs to see what herder is building, which decisions are settled, and how to verify the result. For current status, see the [public roadmap board](https://github.com/orgs/herder-sh/projects/1). For active implementation, follow the linked GitHub issues and check their acceptance criteria before starting a PR.

## In the roadmap

| Phase | Scope and acceptance criteria |
| --- | --- |
| P48 · Artifact panel | [Select, comment on and edit an artifact beside the session](artifact-comments.md) |
| P45 · Asks | [Asks reach the owner only when they must](asks.md) |
| P44 · Machine workload | [CPU, memory, disk and agents working on each machine](machine-workload.md) |
| P43 · Native tasks | [Requests become tasks the agent sees through, with tracker write-back](agent-todos.md) |
| P42 · Basecamp and Jira tasks | [Tracker tasks in one screen; agent tasks run on their own](trackers.md) |
| P41 · Skills on the hub | [One skill library for every linked machine](hub-skills.md) |
| P40 · Web app | [herder in a browser, no app needed](web-app.md) |
| P40.31 · Web app through local herder | [Reach a LAN-only hub through the daemon on the browser's computer (proposed)](web-local-bridge.md) |
| P39 · Personal agent | [One chat that runs all your work](personal-agent.md) |
| P36 · Scheduled jobs | [Hub-owned schedules, runs on any eligible machine](scheduled-jobs.md) |
| P32 · Web artifacts | [Product spec and implementation issues](https://github.com/herder-sh/herder/issues/878) |
| P31 · Apple Watch | [Session replies and the status widget](apple-watch.md) |
| P30 · Integrations and plugins | [Integration catalog and management](integrations.md) |

## Published designs

- [Setup, devices, and passkeys](../../design/onboarding/README.md)
- [Apple app design](../apple-design.md)
- [Terminal UI design](../tui-design.md)
