# on-demand-server Specification

## Purpose
Serve the page without an idle process: systemd holds the port, the server starts at the first
connection and stops by itself, and the page polls the API at low cost.

## Requirements

### Requirement: Socket activation
`csb serve` SHALL take the socket inherited from systemd (`LISTEN_FDS`, descriptor 3), otherwise open
`--port` itself (default 8737). `--port 0` SHALL print the chosen port on stdout.

#### Scenario: First connection
- **WHEN** Firefox opens `http://127.0.0.1:8737/` with no active server
- **THEN** systemd starts `csb serve` on the inherited socket and the page displays

### Requirement: Stop on inactivity
`csb serve` SHALL stop by itself after 10 minutes without a request.

#### Scenario: Hidden tab
- **WHEN** the tab of the board stays hidden for 10 minutes
- **THEN** the page sends no request and the server stops

### Requirement: Polling with ETag
The page SHALL poll `/api/board` every 5 seconds while the tab is visible. The version SHALL combine
a startup nonce, `PRAGMA data_version` and the write counter of the server, and an equal
`If-None-Match` SHALL give 304.

#### Scenario: Write by an agent
- **WHEN** an agent writes the database through `csb` while the page is open
- **THEN** the next request receives 200 with the new version, without a click

### Requirement: One request at a time
The server SHALL handle requests one at a time, MUST NOT keep a connection open (no SSE and no
WebSocket) and MUST NOT keep a thread beyond one request.

#### Scenario: Launching an agent
- **WHEN** a request launches an agent
- **THEN** the response returns without waiting for the agent to finish, detached in its own unit
