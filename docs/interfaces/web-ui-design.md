# Web UI Design & Feature Parity

## Phase 9.2 implementation

[ADR 0019](../adr/0019-browser-console.md) defines the trust boundary. The [browser operation matrix and transfer design](../api/browser.md) take precedence over early design proposals. See [development and deployment](../development/web.md).

React Router uses the /console base. /login restores or starts a session. / displays the authenticated overview. /files, /nodes, /transfers, /repairs, /activity and /settings provide the management views. Unknown paths show a return link. The coordinator has no general events feed or physical collection operation. Do not fabricate either.

```mermaid
flowchart LR
  Route[Route] --> Gate[Session query]
  Gate -->|Anonymous| Login[Login form]
  Gate -->|Authenticated| Shell[Shell]
  Shell --> Query[Cluster query]
  Query --> Client[Typed fetch client]
  Client -->|Validated response| Cache[Memory cache]
  Cache --> View[Overview snapshot]
  Client -->|Expired| Gate
  Client -->|Failed| Error[Error and manual retry]
```

The [web package](../../apps/web/src) separates contracts, HTTP handling, authentication, presentation, formatting and entrypoint. Query keys are `[session]` and `[admin, path]`. Paths include identifiers and list parameters. No persisted cache. The session query runs on mount, focus and at the reported deadline. It does not renew the lease. Cluster data loads on view entry and explicit refresh. The timestamp is a client observation. No continuous health polling or synthetic charts. Errors replace stale metrics. Sign-out cancels queries and drops administrative data. Expiry removes the shell. Invalidate affected keys on confirmed mutations. Reconcile uncertain results before showing fresh status.

The JSON client uses same-origin fetch, a 15-second deadline (120 seconds for file verification), cancellation, runtime checks on used responses and no automatic retries. Manual retry is for reads. Keep long-running transfers separate from that JSON deadline. Zod schemas mirror protocol records and infer TypeScript types. Session and summary guards check the remaining shapes. Unexpected closed-enum values produce an error. No machine-readable schema currently owns all the endpoints. Preserve unknown values as unknown, validate safe integers before rendering and extend real fixture tests alongside changes.

Use React text nodes for filenames, identifiers, search results, node names, repair and transfer descriptions. Avoid HTML injection and raw diagnostics. Use binary capacity units, local display dates from original strings, elapsed durations, compact identifiers with full values available in detail views and explicit RF labels. Never change persisted timestamps. Distinguish unavailable, missing, corrupt and retired. Use textual labels, visible focus, labelled controls, status and alert roles, reduced motion and native dialogs with keyboard dismissal and focus return. Target WCAG 2.2 AA. No conformance claim is made.

### Administrative interactions

| Action | Required presentation |
| --- | --- |
| Rename | Show the file ID, old and proposed name and the confirmed returned metadata. |
| Delete | Confirm logical deletion. Physical generations may remain shared and retained. |
| [Add device](../deployment/onboarding.md) | Review public fields or use manual entry. Require explicit approval and show authoritative quota and placement on success. Confirm identity, endpoint and failure domain. Use an operator-provisioned credential reference only. Never collect node secrets. |
| Drain | Show requested intent, dependencies, outstanding work and blocked counts until refreshed. |
| Cancel drain | Show the returned intent. Do not promise to undo completed copies. |
| Retire | Require confirmation and coordinator approval. A pending request is not retirement. |
| Evaluate repair | Explain that evaluation may enqueue work. Refresh job and protection state before claiming recovery. |
| Verify file | Show the returned integrity status and replica observations separately from availability. |

## Appearance and interaction

Use white surfaces, ink #191b21 and muted text #60636c. The primary action is #3455d5. Green #06704e and red #b32825 accompany text. System type at 14px with 1.5 line height, tabular numbers and monospace identifiers keep data readable. Panels use a 7px radius and a 20px gap. Square marks, an SVG disk stack and the real node topology carry the pixel theme.

Cards appear over 160 ms. Hover lifts them two pixels in two steps over 140 ms and reveals a small corner mark. Buttons move one pixel on press. Rows change background on hover or focus. Three loading squares advance in steps over 750 ms. Reduced motion disables transitions, transforms and animation. The status text stays visible. Below 881px the menu collapses. At 650px or less, file and transfer rows stack their labelled fields. Keyboard and focus checks cover selected paths. Screen reader and high-contrast testing remain open.

## Data flow

The session shell owns the in-memory transfer queue. Leaving a page keeps work visible. Leaving the shell cancels local work. Refresh reads coordinator observations. The overview marks a snapshot older than one minute. File search runs on the server. File ordering and transfer filters apply to one page. Activity combines separate reads, so it cannot establish a timeline. Settings shows the lease at the last check.

```mermaid
flowchart TD
  Select[Select node] --> Inspect[Read node and drain state]
  Inspect -->|Active| Start[Confirm drain]
  Start --> Refresh[Refresh coordinator state]
  Refresh --> Inspect
  Inspect -->|Draining| Choice{Action}
  Choice --> Cancel[Confirm cancellation]
  Cancel --> Refresh
  Choice --> Gate{Safe to retire}
  Gate -->|No| Wait[Review dependencies and jobs]
  Gate -->|Yes| Confirm[Confirm permanent retirement]
  Confirm --> Check[Coordinator rechecks eligibility]
  Check --> Refresh
```

```mermaid
flowchart LR
  File[Manifest entry] --> Generation[Generation report]
  Job[Repair attempt] --> Generation
  Generation --> Evaluate[Confirm evaluation]
  Evaluate --> Report[Read returned observations]
  Report --> List[Refresh job list]
  List --> Job
```

A job indicates scheduled work. Only a subsequent observation can show whether protection changed. Placement classifications grant no deletion authority.
