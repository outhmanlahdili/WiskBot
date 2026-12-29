# Per-bot Linux computer

The computer is opt-in. Existing bots keep their current workspace behavior. Enabling it sets `permissions.sandbox` in the bot's config. The bot's existing execution mode also controls where its computer runs.

## Start a computer

1. Install the Docker CLI and a Linux container engine on the execution host. Check that `docker version` shows a running server. The Windows desktop uses the local Docker Engine named pipe. A Linux daemon uses `/var/run/docker.sock`. Only the WiskBot process on that host needs Docker access.
2. In **Details → Computer**, enable **Linux computer**, choose **This PC** or **24/7 Daemon**, and save. This choice also moves scheduled runs to the selected execution mode.
3. For a VPS, run a matching version of `wiskbot-daemon` on the Linux machine, configure the authenticated remote connection in Settings and click **Sync now**. Several bots can share one daemon. A locally managed daemon still runs on the PC. Never expose the Docker socket over the network.
4. Click **Start**. Docker pulls `python:3.13-alpine` on first use if it isn't cached. Open **Files** to list the top level of `/work`. Ask the bot to write `hello.py`, approve the file contents, then approve `python3 hello.py`. Check the output in chat.
5. Stop the computer before disabling it, changing hosts or deleting the bot. The desktop also tries to stop it automatically, but cannot confirm shutdown on an unreachable host. Stop and restart keep files. A stopped computer rejects tool calls until started.

## Boundaries

- Each computer runs as UID 65534 with a read-only root, no external network, no host folder or Docker socket mounts, one CPU, 256 MiB of memory and a 64-process limit. Commands have a 60-second timeout. Cancelling a running command can stop the entire bot container.
- Built-in file and shell tools run in the computer. Writes, edits and shell commands require individual approval, including scheduled actions. Host MCP tools are unavailable. The model, memory, web tools, account connectors and folder watchers remain separate services with their own permissions. A cloud model can receive tool results.
- Docker volumes use host disk space without a size quota. Monitor free space. The volume and container stay on their host. Sync transfers bot settings, not computer files. Keep the host-local `bots/<id>/sandbox.id` with backups of the corresponding Docker volume. Removing a bot does not delete its Docker data.
- A container shares the engine's Linux kernel. Treat Docker access, the daemon token and the image source as trusted infrastructure. Never put secrets in a bot's workspace. See [Docker Engine security](https://docs.docker.com/engine/security/).

## Verify on a Docker host

Run `cargo test -p wiskbot-core docker_isolation_and_persistence -- --ignored` in a checkout with a Linux Docker engine. The test starts two temporary computers, checks isolation and persistence, then removes the containers and volumes it created.
