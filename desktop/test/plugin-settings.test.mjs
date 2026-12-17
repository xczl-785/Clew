import assert from "node:assert/strict";
import test from "node:test";
import {
  createPluginSettingsHandlers,
  visiblePluginSnapshot,
} from "../src/main/plugin-settings.ts";

const item = {
  id: "context7",
  name: "Context7",
  description: "Official documentation",
  version: "1.0.0",
  installed: true,
  enabled: true,
  hasCredential: false,
  status: "enabled",
  mcpStatus: "not_checked",
  skillStatus: "mounted",
  mcp: {
    id: "context7",
    transport: "streamable_http",
    endpoint: "https://mcp.context7.com/mcp",
    enabledTools: ["lookup"],
  },
  skill: { name: "context7", description: "Look up documentation" },
};
const revision = "fixture-revision";
const snapshot = { version: revision, items: [item] };
function setup() {
  const calls = [];
  const currentOwner = {};
  let mounted;
  const f = {
    response: snapshot,
    routes: createPluginSettingsHandlers({
      owner: () => currentOwner,
      resolveRepo: (p) => (p === undefined ? undefined : "/registered"),
      checkRepo: async (p) => {
        assert.equal(p, "project");
        return "/registered";
      },
      query: async (req) => {
        calls.push({ ...req });
        return f.response;
      },
      protectedInput: () => ({
        mount: async (scope, id, bounds) => {
          mounted = scope;
          calls.push({ op: "mount", scope, id, bounds });
          return { ready: true, hasValue: false };
        },
        consume: async (scope) => {
          assert.equal(scope, mounted);
          return "synthetic-secret";
        },
        complete: (scope, saved) =>
          calls.push({ op: "complete", scope, saved }),
      }),
    }),
  };
  return { ...f, update: (r) => (f.response = r), calls };
}

test("only known safe fields go back to ordinary renderer", () => {
  const data = visiblePluginSnapshot({
    ...snapshot,
    items: [
      {
        ...item,
        secret: "synthetic-private",
        diagnostic: "upstream echoed synthetic-private",
        mcp: { ...item.mcp, authorization: "synthetic-private" },
      },
    ],
  });
  assert.deepEqual(data, snapshot);
  assert.throws(
    () =>
      visiblePluginSnapshot({
        ...snapshot,
        items: [
          {
            ...item,
            mcp: { ...item.mcp, endpoint: "https://secret@example.com/mcp" },
          },
        ],
      }),
    /invalid_data_reply/,
  );
});

test("read/edit/check stay scoped to different explicit routes", async () => {
  const { routes, calls } = setup();
  await routes.pluginsSettings();
  await routes.pluginsWrite("project", revision, "context7", "install");
  await routes.pluginsCheck("project", revision, "context7");
  assert.deepEqual(calls, [
    { op: "pluginsSettings", repo: undefined },
    {
      op: "pluginsWrite",
      repo: "/registered",
      version: revision,
      pluginId: "context7",
      action: "install",
    },
    {
      op: "pluginsCheck",
      repo: "/registered",
      version: revision,
      pluginId: "context7",
    },
  ]);
  await assert.rejects(
    routes.pluginsWrite(
      "project",
      revision,
      "context7",
      "install",
      "raw-secret",
    ),
    /invalid_plugin_request/,
  );
  await assert.rejects(
    routes.pluginsCheck(undefined, revision, "context7"),
    /invalid_plugin_request/,
  );
});

test("credential destination uses plugin and revision; stale writer does not consume or save", async () => {
  const { routes, update, calls } = setup();
  const bounds = { x: 10, y: 10, width: 300, height: 30 };
  await routes.pluginProtectedKeyMount(
    "project",
    revision,
    "context7",
    "native-field",
    bounds,
  );
  update({ ...snapshot, version: "later-revision" });
  await assert.rejects(
    routes.pluginsWrite("project", revision, "context7", "credential_save"),
    /version_conflict/,
  );
  assert(!calls.some((call) => call.op === "pluginsWrite"));
  update(snapshot);
  const result = await routes.pluginsWrite(
    "project",
    revision,
    "context7",
    "credential_save",
  );
  assert.deepEqual(result, snapshot);
  assert.equal(
    calls.find((call) => call.op === "pluginsWrite").secret,
    "synthetic-secret",
  );
  assert.equal(calls.at(-1).saved, true);
});
