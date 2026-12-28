// Independent peer: no runtime library or implementation shared with the host.
const fs = require("node:fs");
const input = require("node:readline").createInterface({ input: process.stdin });
let settings = {};
fs.writeFileSync("created", "1");
input.on("line", line => {
    const { id, instance, method, params } = JSON.parse(line);
    let result;
    switch (method) {
        case "hello": result = params; break;
        case "validate": result = { valid: true }; break;
        case "start":
        case "reload":
            settings = params.settings;
            result = { ready: true, applied: true, revision: params.revision };
            break;
        case "stop":
            fs.writeFileSync("clean", "1");
            result = { stopped: true };
            break;
        case "echo": result = [params, settings]; break;
        default: throw Error("undeclared");
    }
    console.log(JSON.stringify({ id, instance, result }));
    if (method === "stop") input.close();
});
