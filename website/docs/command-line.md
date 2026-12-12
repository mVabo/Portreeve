# Command line

Started without arguments, `portreeve` opens the app. Two options do their work in the
terminal instead, without a window.

## `--probe` {#probe}

Prints what each configured engine reports.

```sh
portreeve --probe
```

This is the quickest way to check which engines Portreeve can reach. Its output is also worth
including in a [bug report](https://github.com/mVabo/Portreeve/issues).

## `--import` {#import}

Copies everything from one running engine into another. The two names are those of the engines
in your [configuration](/docs/engines): first the one to copy from, then the one to copy into.

```sh
portreeve --import Moby Colima
```

Existing items are kept, nothing is removed from the source, and containers arrive stopped.
This is the same as "Import from another engine" in Settings → Engines.
