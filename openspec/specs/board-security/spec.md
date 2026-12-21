# board-security Specification

## Purpose
Prevent a site opened in Firefox from launching an agent or writing the database through the local
server `127.0.0.1:8737`, and prevent the text of tasks from running in the page.

## Requirements

### Requirement: Local listening and checked Host
The server SHALL listen on `127.0.0.1` only and SHALL refuse any request whose `Host` header is not
`127.0.0.1:<port>` or `localhost:<port>`.

#### Scenario: DNS rebinding
- **WHEN** a request arrives with `Host: evil.example:8737`
- **THEN** the server answers 403 without reading or writing the database

### Requirement: Token, Origin and Content-Type
Every `/api/*` route SHALL require the `X-Board-Token` header equal to the random token (32 bytes)
drawn at startup and served in `<meta name="board-token">`. Every POST SHALL also require `Origin`
equal to `http://<Host>`, `Content-Type: application/json` and a body of 64 KiB at most. One
exception: `POST /api/uploads` SHALL require an exact image `Content-Type` (`image/png`,
`image/jpeg`, `image/webp`, `image/gif`, outside the simple CORS list, so subject to the preflight),
content of that type (signature checked) and a body of 10 MB at most. The server SHALL generate the
file name and MUST NOT use a name or a path that comes from the client.

#### Scenario: Image sent by a third-party site
- **WHEN** a third-party site sends an image to `/api/uploads`
- **THEN** the browser blocks the preflight, or the server answers 403 (Origin) or 415 (type), and
  no file is written

#### Scenario: POST without Origin
- **WHEN** a POST arrives with the right token but without `Origin`, or with `Origin: null`
- **THEN** the server answers 403

#### Scenario: Body too large
- **WHEN** a POST carries a body of more than 64 KiB
- **THEN** the server answers 413

#### Scenario: Stale token
- **WHEN** the page sends the token of a previous startup
- **THEN** the server answers 403 and the page reloads itself once

### Requirement: No cross-origin reads
The server MUST NOT send an `Access-Control-*` header. It SHALL send a strict CSP with
`frame-ancestors 'none'`, `X-Content-Type-Options: nosniff` and `Cache-Control: no-store`.

#### Scenario: CORS preflight
- **WHEN** a third-party site sends an `OPTIONS` preflight request
- **THEN** the response carries no `Access-Control-*` header

### Requirement: Database text rendered as data
The page SHALL render every text that comes from the database with `x-text` or with `fmt()`, which
escapes first. A link that comes from the database SHALL go through `safeUrl()` (http and https
only). The page MUST NOT contain an inline script.

#### Scenario: Hostile text in a task
- **WHEN** the title or the body of a task contains `<script>`, `<img onerror=…>`, a `javascript:` link or `x-data`
- **THEN** the page displays this text as it is and runs nothing

### Requirement: Processes without a shell
Every process that csb launches SHALL go through `std::process::Command` with an argv. csb MUST NOT
call `sh -c`. The prompt goes through stdin or as a single argument.

#### Scenario: Title with metacharacters
- **WHEN** an agent is launched on a task whose title contains `; rm -rf ~`
- **THEN** the title arrives in the prompt as text, and no command is interpreted
