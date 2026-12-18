# Workshop production reports

Each candidate retains its own production report in the local Workshop
conversation. The report stays on the card after rendering and reopening.
A normal status line remains temporary.

A composer can include one issue in a report_status action.

```json
{
  "action": "report_status",
  "status": "Arranging the lead with the physical guitar",
  "issue": {
    "requested": "Lead / requested guitar plugin",
    "actual": "Physical guitar",
    "reason": "Requested plugin was unavailable",
    "unmet": false
  }
}
```

Use the assignment language. Set unmet to true for outstanding requirements.
Include the part in requested and reuse that exact string to correct a report.
Each text field accepts 1 to 160 printable characters. A candidate retains the
latest 32 distinct requests. Do not put private logs or paths in a report.

The card separately counts failed sound-related tool calls across attempts.
These counts include recovered errors. A successful search with no matching
instrument does not count as a failed call. The composer must report any
resulting substitution. Reports do not change the score, pause production,
or grant permissions.
