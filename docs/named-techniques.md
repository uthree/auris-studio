# Choosing an instrument technique

Use inspect_instrument on the intended track. When an instrument exposes a
writable Technique or Articulation choice list, the techniques field gives
its keys and labels. Pass a label to set_instrument_params.

```json
{"edits":[{"track":1,"param":"technique","value":"Pizzicato"},{"track":2,"param":"technique","value":"Slap"}]}
```

Technique names follow the current instrument. For example, Harmonics
resolves to index 1 on physical guitar and 4 on physical bass. ASCII case
is ignored. The shorthand pizz, harmonic and pull resolve to pizzicato,
harmonics and pop. Other choice controls accept their exact key and label.
Numbers still use the existing value domain.

This is a static track setting. Automation may override it. Unsupported
and ambiguous choices reject the batch before any writes. No keyswitch
notes, replacement patches or approximations are silently inserted.
