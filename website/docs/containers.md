# Containers

What you can do with containers, projects, images and volumes beyond looking at them.

## Run a container

**Run** on the Containers page, or the play button on an image, opens a form:

- **Image**, **name**, **ports** (`8080:80`, `127.0.0.1:8080:80`, `53:53/udp`),
  **environment** (`KEY=value`), **volumes** (`name:/path`, `/host/folder:/path:ro`) and the
  **restart** policy.
- **More options** adds the command and entrypoint, working directory, user, hostname,
  network, extra hosts, memory and CPU limits, labels, and switches for an interactive
  terminal, an init process, a read-only filesystem, privileged mode and removal on exit.

The image is pulled first if the engine does not have it. The form shows the `docker run`
command it amounts to, ready to copy.

## Edit a container

**Edit** on a container opens the same form with its current settings. A container's settings
cannot be changed in place, so saving makes a new container of the same name and removes the
old one. Named and anonymous volumes carry over; anything written elsewhere inside the old
container does not. If the new container cannot be created or will not start, the old one is
put back as it was.

## Shell

The **Shell** tab opens a terminal inside a running container: bash where the image has it,
sh otherwise. Scroll back with the mouse wheel; typing returns to the prompt.

## Files

The **Files** tab lists the folders of a running container. Click a folder to open it, use
the download button to save a file (or a folder, as a `.tar` archive) to your machine, and
**Copy in** to put files and folders from your machine into the folder you are looking at.
It needs `ls` in the container, so images without a shell cannot be browsed.

## Compose projects

**Compose** on the Containers page opens a `compose.yaml`:

- **Up** creates and starts what is missing or changed.
- **Pull and recreate** fetches newer images first.
- **Down** stops and removes the project's containers and networks.

This runs `docker compose` against the engine Portreeve is connected to, so the `docker`
command with its compose plugin has to be installed. Projects already on the engine have the
same page behind the file button on their row, as long as their compose file is on this
machine.

The scroll button on a project's row shows the **logs of all its services** together, in the
order they were written, one colour per service. Click a service to hide it, Alt-click to
show only that one, and **Save to file** to keep what is on show.

## Image updates

Once a day, and when you press **Check for updates** on the Images page, Portreeve asks the
registries whether the images on the engine have newer versions. Those that do are marked.
**Pull** fetches the newer image; **Update** on a container that uses it pulls and then
replaces the container, the same way Edit does. Images built on the engine are not checked.
Turn the daily check off under Settings, Updates.

## Volume backups

On the Volumes page, each volume can be **backed up** to a `.tar` file and **restored** from
one. Restoring unpacks the file over what is in the volume: files of the same name are
replaced, others stay. For a consistent copy of a database, stop its container first.

## Notifications

Portreeve says so when a container:

- exits on its own with an error, or runs out of memory,
- turns unhealthy,
- keeps restarting (three times within a minute, said once per bout).

Stopping or restarting a container yourself is not reported. While the window is in the
background the same goes to the system's notifications. Each kind has a switch under
Settings, Notifications.

## Menu bar and tray icon

On macOS and Windows an icon shows how many containers are running; its menu opens Portreeve
and starts, stops and restarts Compose projects. With **Keep running when the window is
closed** switched on, closing the window leaves Portreeve running behind the icon so that
notifications keep coming. Linux has no icon yet.

## New versions of Portreeve

Portreeve asks GitHub once a day whether there is a newer release and shows a note in the
sidebar when there is. Nothing about your machine is sent. Turn it off under Settings,
Updates.
