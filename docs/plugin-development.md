# v1.0 Plugin Development Rules

## Ownership

Plugin developers own all business behavior.

- business logic
- business configuration, data and logs
- business UI, tray integration and desktop integration
- platform-specific implementations
- threads, timers, windows and external resource cleanup
- plugin builds, tests, packages and releases

PlugHelm Core provides the public contract and runtime mechanism. A plugin must not depend on Core internals, process relationships, installation paths or private data of another plugin.

## Choose the execution type

The plugin must declare exactly one `kind` in `plugin.yml`.

`kind: library` is for a trusted dynamic library that uses the public C ABI. It is suitable for low-latency calls and public host callbacks. The library shares the Core address space, so a crash, memory error, infinite loop or bad unload can affect Core.

`kind: process` is for an executable that uses the public IPC protocol. It is suitable for complex business code, an independent runtime, plugin-owned UI, long-running work and fault isolation.

The file suffix never determines `kind`. The manifest does.

## Required manifest

The only plugin manifest is `plugin.yml`. A plugin must not create `plugin.json`, a second index or a runtime-specific catalog.

Every runnable node declares these fields.

```yaml
id: example
name: Example
version: 1.0.0
kind: library
platform: linux
arch: x86_64
abi: 1
entry: libexample.so
actions:
    ping: Ping
```

Process plugins use `protocol` in place of `abi`.

```yaml
kind: process
platform: windows
arch: x86_64
protocol: 1
entry: example.exe
```

`id` is the stable public identity. `name` is display text. `version` is the plugin version. `platform`, `arch`, `abi` or `protocol`, and `entry` must describe the actual package. `entry` is a single file name inside the plugin directory. A plugin must not rely on a parent group, file name or host environment to fill in missing fields.

## Package and data boundaries

The plugin ZIP contains only:

```text
plugin.yml
plugin program
required read-only resources
```

At runtime, the plugin uses its own paths.

```text
plugins/<path>/
    plugin.yml
    program and read-only resources

data/<path>/
    plugin configuration, data and business logs
```

A plugin must write only to its own data directory. It may read its own program directory and bundled read-only resources. It must not modify its program or manifest, modify `data/plugin.yml`, read another plugin's private directory, or write business data to the Core diagnostic log.

The plugin owns its configuration format and migrations. Core does not parse, rewrite, back up or restore plugin business data.

## Library plugin rules

A library plugin exports:

```c
int32_t plughelm_v1(uint32_t operation, const uint8_t *data, size_t size, uint8_t *output, size_t capacity, size_t *written);
```

The plugin checks operation numbers and payload lengths, keeps borrowed pointers only for the current call, returns failures through the ABI, releases resources after failed startup, and finishes its threads, timers, windows and callbacks before stop returns. It must not propagate a panic or language exception across the C ABI.

Long-running work belongs to plugin-owned workers. The Core call thread must not be blocked by an unbounded business operation.

## Process plugin rules

A process plugin reads public requests from standard input and writes public responses to standard output.

- standard output contains protocol frames only
- logs go to standard error or the plugin's own log
- every response carries the matching request ID
- requests and responses obey the protocol size limit
- unknown operations, invalid payloads, duplicate requests and stop requests have defined results
- EOF, protocol failure and Core exit release plugin resources
- exit status and protocol failure are observable by Core

A process plugin owns its child processes, threads, windows, network connections, temporary files and timers. It releases them before the process exits.

## Actions and capabilities

Action IDs are stable public interfaces. Their input, output, failure result and idempotency must be documented by the plugin. Core routes actions and does not interpret business fields.

Capability names include an explicit version such as `display.capture.v1`. A caller depends on the capability name and public data format, never on the provider's plugin ID, path, file name or internal implementation.

No provider returns `unavailable`. Multiple providers return `ambiguous`. A stopped provider produces an observable call failure. A plugin must not silently choose a provider by directory order.

## UI rules

Business UI belongs to the plugin. Core does not create plugin windows.

The plugin creates and releases its windows, tray items, file pickers, UI threads and callbacks. UI shutdown and plugin stop must release those resources. Linux and Windows UI implementations may differ. Headless business logic must still build and test in Ubuntu 22.04 Docker.

UI tests do not replace headless protocol and lifecycle tests. A management UI, if provided, uses the public control interface and cannot read or modify another plugin's private files.

## Cross-platform builds

Each supported platform and architecture is built and tested in its matching environment.

- Linux plugin builds and runtime tests use Ubuntu 22.04 x64 Docker
- Windows plugin builds and runtime tests use an isolated Windows directory
- manifest fields match the actual binary
- platform-specific code stays in the plugin repository
- Windows UI dependencies do not enter a Linux build
- Linux shared objects and Unix-only interfaces are not published as Windows artifacts
- one platform's test result never replaces another platform's result

The plugin provides its own platform implementation while keeping public action and capability semantics consistent.

## Required tests

Every plugin repository has these checks.

### Manifest and package

- parse `plugin.yml` independently
- validate required fields and field combinations
- validate `kind` with `abi` or `protocol`
- validate the entry file and package-relative path
- validate platform, architecture and entry suffix
- verify that the ZIP contains only allowed files

### Headless runtime

- install into a disposable root
- discover the plugin through the real Core
- start, call and stop through the public interface
- define results for invalid actions, invalid input, duplicate start and duplicate stop
- expose startup failure, crash and stop timeout
- write only to the plugin data directory
- clean all processes, windows, threads, temporary files and test directories

### UI

A UI plugin additionally tests its windows, tray integration, input, close behavior and stop cleanup. UI tests must not modify a user's production configuration.

## Management UI and plugin UI

PlugHelm's management UI is an independent App with Windows, Linux and Web renderers. The renderers share a platform-neutral model and call only the Core JSONL control interface.

The plugin owns its own Windows UI, Linux UI and WebUI. It may declare the optional `ui` object in the same `plugin.yml`:

```yaml
ui:
    kind: both
    open: ui.open
    close: ui.close
    url: ui.url
```

The declared action IDs must exist in `actions`. The management UI calls `ui.open`, `ui.close` and `ui.url`. The plugin creates and destroys its own windows, Web services, UI threads and callbacks. The management UI does not embed arbitrary native windows or inspect plugin HTML.

## Startup Debug logging

The plugin writes its Debug log below its own `data/<path>/`. It records startup begin and ready or failed, version, platform, architecture, configuration loading, ABI or IPC handshake, important action results, UI open and close results, and shutdown cleanup. It omits passwords, tokens, private keys, complete business records and other plugin data.

For process plugins, stdout is reserved for protocol responses. Debug output goes to stderr or the plugin's own data log. Core's `data/logs/plughelm.log` contains platform events only.

## Release evidence

Before release, record the source revision, build target, final `plugin.yml`, package file list, real runtime results for the target platform, lifecycle failure results and the complete ZIP SHA-256.

Do not put source code, test programs, Cargo target directories, personal configuration, signatures, certificates, authorization tables, trust tables or unrelated scripts in the plugin ZIP.
