// Desktop proof only: a real, isolated model/MCP HTTP double, never a user service.
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { newFixture, receipt } from "./fixture.mjs";

export const invokeQuestion = "QA: include the MCP fixture receipt.";
export const rejectQuestion = "QA: attempt the same tool but reject it.";
export const toolResult = "CLEW_MCP_SYNTHETIC_RECEIPT";
export const rejectedResult = "QA: no MCP invocation was allowed.";
const sessionId = "qa-synthetic-private-mcp-session";
const toolName = "numbered_receipt";

function json(res, body, headers = {}) {
  res.writeHead(200, { "Content-Type": "application/json", ...headers });
  res.end(JSON.stringify(body));
}

async function decode(req, max = 1024 * 1024) {
  const chunks = [];
  let bytes = 0;
  for await (const chunk of req) {
    assert((bytes += chunk.length) <= max, "fixture request exceeded bound");
    chunks.push(chunk);
  }
  return JSON.parse(Buffer.concat(chunks).toString("utf8"));
}

function sendChat(res, delta, finishReason) {
  res.writeHead(200, {
    "Content-Type": "text/event-stream",
    "Cache-Control": "no-cache",
  });
  res.end(
    `data: ${JSON.stringify({
      id: "qa-mcp-chat",
      object: "chat.completion.chunk",
      created: 1,
      model: "qa-model",
      choices: [{ index: 0, delta, finish_reason: finishReason }],
    })}\n\ndata: [DONE]\n\n`,
  );
}

export async function newMcpDesktopFixture() {
  const app = await newFixture();
  const counts = { hello: 0, ready: 0, list: 0, call: 0, delete: 0 };
  const resources = { hello: 0, ready: 0, delete: 0 };
  let failResourcesOnce = false;
  const snapshots = [];
  const faults = [];
  let failInitOnce = false;
  let pendingList;
  function holdNextList() {
    assert(!pendingList);
    let release;
    const wait = new Promise((resolve) => (release = resolve));
    pendingList = { wait, release };
    return release;
  }
  const server = createServer(async (req, res) => {
    try {
      assert.equal(req.socket.remoteAddress, "127.0.0.1");
      assert.equal(req.headers.authorization, undefined);
      if (req.url === "/mcp-resources") {
        const resourceSession = "qa-resources-only-session";
        if (req.method === "DELETE") {
          assert.equal(req.headers["mcp-session-id"], resourceSession);
          resources.delete++;
          return res.writeHead(204).end();
        }
        assert.equal(req.method, "POST");
        const body = await decode(req);
        assert.equal(body.jsonrpc, "2.0");
        if (body.method === "initialize") {
          resources.hello++;
          if (failResourcesOnce) {
            failResourcesOnce = false;
            return res.writeHead(503).end("resource-check-private-detail");
          }
          return json(
            res,
            {
              jsonrpc: "2.0",
              id: body.id,
              result: {
                protocolVersion: "2025-11-25",
                serverInfo: { name: "qa-resources-only", version: "1" },
                capabilities: { resources: {} },
              },
            },
            { "MCP-Session-Id": resourceSession },
          );
        }
        assert.equal(req.headers["mcp-session-id"], resourceSession);
        assert.equal(
          body.method,
          "notifications/initialized",
          "Settings must not list tools/resources or read resources",
        );
        resources.ready++;
        return res.writeHead(202).end();
      }
      if (req.url === "/mcp") {
        if (req.method === "DELETE") {
          assert.equal(req.headers["mcp-session-id"], sessionId);
          counts.delete++;
          return res.writeHead(204).end();
        }
        assert.equal(req.method, "POST");
        const body = await decode(req);
        assert.equal(body.jsonrpc, "2.0");
        if (body.method === "initialize") {
          counts.hello++;
          if (failInitOnce) {
            failInitOnce = false;
            return res.writeHead(503).end("private-fixture-probe-detail");
          }
          return json(
            res,
            {
              jsonrpc: "2.0",
              id: body.id,
              result: {
                protocolVersion: "2025-11-25",
                serverInfo: { name: "synthetic-local", version: "1" },
                capabilities: { tools: {} },
              },
            },
            { "MCP-Session-Id": sessionId },
          );
        }
        assert.equal(req.headers["mcp-session-id"], sessionId);
        if (body.method === "notifications/initialized") {
          counts.ready++;
          return res.writeHead(202).end();
        }
        let result;
        if (body.method === "tools/list") {
          counts.list++;
          const held = pendingList;
          if (held) {
            await held.wait;
            pendingList = undefined;
            if (res.destroyed) return;
          }
          result = {
            tools: [
              {
                name: toolName,
                description: "Return one numbered synthetic receipt.",
                inputSchema: {
                  type: "object",
                  properties: { label: { type: "string" } },
                  required: ["label"],
                  additionalProperties: false,
                },
              },
            ],
          };
        } else {
          assert.equal(body.method, "tools/call");
          counts.call++;
          assert.equal(body.params.name, toolName);
          assert.deepEqual(body.params.arguments, { label: "approved-qa" });
          result = { content: [{ type: "text", text: toolResult }] };
        }
        return json(res, { jsonrpc: "2.0", id: body.id, result });
      }
      if (req.url === "/v1/models" && req.method === "GET") {
        return json(res, { object: "list", data: [{ id: "qa-model" }] });
      }
      assert.equal(req.method, "POST");
      assert.equal(req.url, "/v1/chat/completions");
      const body = await decode(req);
      const messages = body.messages;
      const user = messages.findLast((entry) => entry.role === "user")?.content;
      const tool = messages.at(-1)?.role === "tool" ? messages.at(-1) : null;
      const listed = (body.tools || []).find((entry) =>
        entry.function.name === "call_mcp_tool",
      );
      snapshots.push({
        user,
        tool: tool?.content || null,
        alias: listed?.function.name || null,
      });
      if (user !== invokeQuestion && user !== rejectQuestion)
        return sendChat(res, { role: "assistant", content: receipt }, "stop");
      if (tool) {
        if (user === invokeQuestion)
          assert.match(tool.content, /CLEW_MCP_SYNTHETIC_RECEIPT/);
        else assert(!tool.content.includes(toolResult));
        return sendChat(
          res,
          {
            role: "assistant",
            content:
              user === invokeQuestion
                ? `QA received: ${toolResult}`
                : rejectedResult,
          },
          "stop",
        );
      }
      assert(listed, "configured MCP tool missing in real model request");
      return sendChat(
        res,
        {
          role: "assistant",
          tool_calls: [
            {
              index: 0,
              id:
                user === invokeQuestion
                  ? "qa-allowed-mcp-call"
                  : "qa-denied-mcp-call",
              type: "function",
              function: {
                name: listed.function.name,
                arguments: JSON.stringify({
                tool: "mcp__desktop-qa__" + toolName,
                arguments: { label: "approved-qa" },
              }),
              },
            },
          ],
        },
        "tool_calls",
      );
    } catch (error) {
      faults.push(error.message);
      if (!res.headersSent) res.writeHead(500);
      res.end();
    }
  });
  const clean = async () => {
    pendingList?.release();
    server.closeAllConnections();
    if (server.listening) await new Promise((resolve) => server.close(resolve));
    await app.clean();
  };
  try {
    await new Promise((resolve, reject) => {
      server.once("error", reject);
      server.listen(0, "127.0.0.1", resolve);
    });
    const origin = `http://127.0.0.1:${server.address().port}`;
    const configPath = path.join(app.home, ".clew", "config.json");
    const config = JSON.parse(await readFile(configPath, "utf8"));
    config.models.services.qa.base_url = origin + "/v1";
    config.permissions.network = "allow";
    await writeFile(configPath, JSON.stringify(config));
    return {
      ...app,
      configPath,
      origin,
      counts,
      snapshots,
      resources,
      failNextResourceCheck: () => {
        failResourcesOnce = true;
      },
      faults,
      failNextCheck: () => {
        failInitOnce = true;
      },
      holdNextList,
      clean,
    };
  } catch (error) {
    await clean();
    throw error;
  }
}
