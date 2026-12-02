# Security policy

## Reporting a vulnerability

Please report security problems **privately**, never in a public issue.

Use GitHub's private vulnerability reporting: open the repository's **Security** tab and choose **Report a vulnerability**, or go straight to [the report form](https://github.com/lsilv4souz4/iron-engine-ui/security/advisories/new). Only the maintainer sees the report.

Include what is affected (crate and version or commit, platform), how to reproduce it, and what an attacker could do with it.

## What happens next

- The report is acknowledged as soon as it is read.
- The maintainer confirms the problem, prepares a fix and agrees with you on when to disclose it.
- Credit is given in the advisory, unless you prefer otherwise.

## Supported versions

The project is at version 0.1 and in development. Fixes go to the latest code on the `main` branch only.

## Scope

Security-relevant areas include the built-in MCP server (`iron-mcp`: tokens, scopes, loopback checks), the security profiles (`iron-security`), the WebView (`iron-webview`), file and image parsing, and the C ABI (`iron-ffi`).
