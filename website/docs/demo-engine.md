# Trying it with the demo engine

The demo engine is a throwaway engine filled with example projects, for looking around
Portreeve without your own containers. The screenshots on this site are taken from it.

It runs as one container on your current engine, so Docker Engine, Rancher Desktop or Colima
has to be running. The script is in the repository, so clone it first:

```sh
git clone https://github.com/mVabo/Portreeve.git
cd Portreeve
```

## Start it

```sh
./scripts/demo-engine.sh up
```

`up` prints the few config lines that point Portreeve at it. Put them in a file of their own
and start Portreeve with [`PORTREEVE_CONFIG`](/docs/configuration#using-another-file) naming
that file, so your own configuration stays as it is.

::: warning
The demo engine's API listens on 127.0.0.1:23750 without authentication while it is up. Remove
it when you are done.
:::

## Remove it

```sh
./scripts/demo-engine.sh down
```

## Screenshots

The pictures in the README and on this site are taken from the demo engine with
`./scripts/screenshots.sh` (macOS).
