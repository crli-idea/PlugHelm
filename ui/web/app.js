(function () {
    "use strict";

    const query = new URLSearchParams(window.location.search);
    const demo = query.get("demo") === "1";
    const state = {
        plugins: [],
        nextId: 1,
        pending: new Map(),
        debug: [],
        unsubscribe: null,
        transport: null,
    };

    const elements = {
        connection: document.getElementById("connection-status"),
        notice: document.getElementById("notice"),
        list: document.getElementById("plugin-list"),
        count: document.getElementById("plugin-count"),
        debug: document.getElementById("debug-log"),
        refresh: document.getElementById("refresh"),
        clearLog: document.getElementById("clear-log"),
        copyLog: document.getElementById("copy-log"),
    };

    function timestamp() {
        return new Date().toLocaleTimeString([], { hour12: false });
    }

    function record(message, detail) {
        const suffix = detail === undefined ? "" : ` ${detail}`;
        state.debug.push(`[${timestamp()}] ${message}${suffix}`);
        state.debug = state.debug.slice(-200);
        elements.debug.textContent = state.debug.join("\n");
        elements.debug.scrollTop = elements.debug.scrollHeight;
    }

    function setConnection(text, level) {
        elements.connection.textContent = text;
        elements.connection.className = `connection ${level || ""}`;
    }

    function setNotice(text, error) {
        elements.notice.textContent = text || "";
        elements.notice.className = `notice${error ? " error" : ""}`;
    }

    function escapeText(value) {
        return String(value ?? "");
    }

    function button(label, handler, disabled) {
        const element = document.createElement("button");
        element.type = "button";
        element.textContent = label;
        element.disabled = Boolean(disabled);
        element.addEventListener("click", handler);
        return element;
    }

    function createTransport() {
        if (demo) {
            return {
                send(line) {
                    const request = JSON.parse(line);
                    const plugin = state.plugins[0];
                    const result = request.op === "list"
                        ? state.plugins
                        : request.op === "call"
                            ? `${request.action} 已调用`
                            : null;
                    window.setTimeout(() => receive(JSON.stringify({
                        id: request.id,
                        ok: true,
                        result,
                    })), 80);
                    record("demo.send", line);
                    if (plugin && request.plugin && request.op === "start") {
                        plugin.status = "ready";
                    }
                },
                onLine(listener) {
                    state.demoListener = listener;
                    return () => {
                        state.demoListener = null;
                    };
                },
                close() {},
            };
        }

        if (window.plughelmControl) {
            return window.plughelmControl;
        }

        return null;
    }

    function receive(line) {
        record("core.recv", line);
        let response;
        try {
            response = JSON.parse(line);
        } catch (error) {
            record("protocol.error", "invalid JSON response");
            setNotice("Core 返回了无法解析的响应", true);
            return;
        }

        const pending = state.pending.get(response.id);
        if (!pending) {
            record("protocol.error", `unknown response id=${response.id}`);
            return;
        }
        state.pending.delete(response.id);
        if (response.ok === true) {
            pending.resolve(response.result);
        } else {
            pending.reject(new Error(response.error || "core_error"));
        }
    }

    function connect() {
        state.transport = createTransport();
        if (!state.transport) {
            setConnection("等待宿主桥接", "error");
            setNotice("Web 管理 UI 需要宿主注入 window.plughelmControl。使用 ?demo=1 可以验证页面。", true);
            record("bridge.missing", "window.plughelmControl");
            return false;
        }

        state.unsubscribe = state.transport.onLine(receive);
        setConnection(demo ? "演示模式" : "已连接", "ready");
        record("bridge.ready");
        return true;
    }

    function send(op, fields) {
        if (!state.transport) {
            return Promise.reject(new Error("bridge_unavailable"));
        }
        const request = { id: state.nextId++, op, ...fields };
        const line = JSON.stringify(request);
        record("core.send", line);
        return new Promise((resolve, reject) => {
            state.pending.set(request.id, { resolve, reject });
            try {
                Promise.resolve(state.transport.send(line)).catch((error) => {
                    state.pending.delete(request.id);
                    reject(error);
                });
            } catch (error) {
                state.pending.delete(request.id);
                reject(error);
            }
        });
    }

    function pluginById(id) {
        return state.plugins.find((plugin) => plugin.id === id);
    }

    function callAction(plugin, action) {
        return send("call", { plugin: plugin.id, action });
    }

    function refresh() {
        setNotice("正在读取插件列表…");
        send("list", {})
            .then((plugins) => {
                state.plugins = Array.isArray(plugins) ? plugins : [];
                render();
                setNotice(`已读取 ${state.plugins.length} 个插件`);
            })
            .catch(showError);
    }

    function showError(error) {
        const message = error instanceof Error ? error.message : String(error);
        record("operation.error", message);
        setNotice(`操作失败：${message}`, true);
    }

    function start(plugin) {
        setNotice(`正在启动 ${plugin.name || plugin.id}…`);
        send("start", { plugin: plugin.id })
            .then(() => refresh())
            .catch(showError);
    }

    function stop(plugin) {
        setNotice(`正在停止 ${plugin.name || plugin.id}…`);
        send("stop", { plugin: plugin.id })
            .then(() => refresh())
            .catch(showError);
    }

    function openPluginUi(plugin) {
        if (!plugin.ui || !plugin.ui.open) {
            return;
        }
        callAction(plugin, plugin.ui.open)
            .then((result) => {
                setNotice(`${plugin.name || plugin.id} 的 UI 已请求打开`);
                record("plugin.ui.open", result || "ok");
            })
            .catch(showError);
    }

    function closePluginUi(plugin) {
        if (!plugin.ui || !plugin.ui.close) {
            return;
        }
        callAction(plugin, plugin.ui.close)
            .then((result) => {
                setNotice(`${plugin.name || plugin.id} 的 UI 已请求关闭`);
                record("plugin.ui.close", result || "ok");
            })
            .catch(showError);
    }

    function openPluginWeb(plugin) {
        if (!plugin.ui || !plugin.ui.url) {
            return;
        }
        callAction(plugin, plugin.ui.url)
            .then((result) => {
                const url = String(result || "").trim();
                if (!url) {
                    throw new Error("empty_ui_url");
                }
                window.open(url, "_blank", "noopener,noreferrer");
                setNotice(`已请求打开 ${plugin.name || plugin.id} 的 WebUI`);
                record("plugin.ui.url", url);
            })
            .catch(showError);
    }

    function actionButton(plugin, action, label) {
        return button(label || action, () => {
            callAction(plugin, action)
                .then((result) => {
                    setNotice(`${action} 已完成`);
                    record(`plugin.action.${action}`, result || "ok");
                })
                .catch(showError);
        }, plugin.status !== "ready");
    }

    function render() {
        elements.count.textContent = String(state.plugins.length);
        elements.list.replaceChildren();
        if (state.plugins.length === 0) {
            const empty = document.createElement("div");
            empty.className = "empty";
            empty.textContent = "没有发现插件";
            elements.list.appendChild(empty);
            return;
        }

        state.plugins.forEach((plugin) => {
            const card = document.createElement("article");
            card.className = "plugin-card";

            const header = document.createElement("header");
            const title = document.createElement("div");
            const name = document.createElement("div");
            name.className = "plugin-title";
            name.textContent = escapeText(plugin.name || plugin.id);
            const id = document.createElement("div");
            id.className = "plugin-id";
            id.textContent = escapeText(plugin.id);
            title.append(name, id);
            const status = document.createElement("span");
            status.className = `status ${escapeText(plugin.status)}`;
            status.textContent = escapeText(plugin.status);
            header.append(title, status);

            const meta = document.createElement("div");
            meta.className = "plugin-meta";
            meta.textContent = `${escapeText(plugin.version)} · ${escapeText(plugin.kind)} · ${escapeText(plugin.platform)}/${escapeText(plugin.arch)}`;

            const actions = document.createElement("div");
            actions.className = "actions";
            actions.appendChild(button("启动", () => start(plugin), plugin.status === "ready" || plugin.status === "starting"));
            actions.appendChild(button("停止", () => stop(plugin), plugin.status !== "ready"));

            const uiActions = document.createElement("div");
            uiActions.className = "ui-actions";
            if (plugin.ui && plugin.ui.open) {
                uiActions.appendChild(button("打开 UI", () => openPluginUi(plugin), plugin.status !== "ready"));
            }
            if (plugin.ui && plugin.ui.url) {
                uiActions.appendChild(button("打开 WebUI", () => openPluginWeb(plugin), plugin.status !== "ready"));
            }
            if (plugin.ui && plugin.ui.close) {
                uiActions.appendChild(button("关闭 UI", () => closePluginUi(plugin), plugin.status !== "ready"));
            }

            const pluginActions = Object.entries(plugin.actions || {});
            pluginActions.forEach(([action, label]) => {
                if (!plugin.ui || ![plugin.ui.open, plugin.ui.close, plugin.ui.url].includes(action)) {
                    actions.appendChild(actionButton(plugin, action, label));
                }
            });

            card.append(header, meta, actions);
            if (uiActions.childElementCount > 0) {
                card.appendChild(uiActions);
            }
            elements.list.appendChild(card);
        });
    }

    function installDemoData() {
        state.plugins = [{
            id: "example",
            name: "Example Plugin",
            version: "1.0.0",
            kind: "process",
            platform: "linux",
            arch: "x86_64",
            status: "ready",
            actions: {
                ping: "Ping",
                "ui.open": "Open UI",
                "ui.url": "Web URL",
            },
            ui: {
                kind: "both",
                open: "ui.open",
                url: "ui.url",
            },
        }];
    }

    elements.refresh.addEventListener("click", refresh);
    elements.clearLog.addEventListener("click", () => {
        state.debug = [];
        elements.debug.textContent = "";
    });
    elements.copyLog.addEventListener("click", () => {
        navigator.clipboard.writeText(state.debug.join("\n"))
            .then(() => setNotice("Debug 已复制"))
            .catch(showError);
    });

    if (demo) {
        installDemoData();
    }
    render();
    if (connect()) {
        refresh();
    }
})();
