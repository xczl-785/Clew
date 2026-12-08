// Synthetic QA only. No credentials, account, user history or network service other than loopback.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtemp, mkdir, realpath, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import path from "node:path";

export const question = "QA: patch the review fixture.";
export const deniedQuestion = "QA: prepare the denied change.";
export const longQuestion =
  "QA: stream until the independent observer releases the gate.";
export const nextQuestion = "QA: second workspace task.";
export const receipt = "QA: request complete.";
export const navHistoryId = "fixture-search-transcript";
export const navHistoryTitle = "QA transcript navigation fixture.";
export const navSearchWord = "NAVMATCHNEEDLE";
export const navEarlierWord = "ARCHEOLOGYONLYNEEDLE";
export const navToolArgMarker = "TOOLARGONLYCANARY";
export const navToolOutputMarker = "TOOLOUTPUTONLYCANARY";
export const navStreamQuestion = "QA: stream for manual scroll review.";
export const modelProbeQuestion =
  "这是连接测试。不调用工具，只输出17乘23的结果。";
export const usageQuestion = "QA: return one metered sample.";
export const navOtherThreadWord = "QA: second workspace task.";
export const transcriptQuestion =
  "Inspect the transcript fixture before replying.";
export const transcriptProgress = "I’ll check the two fixture files first.";
export const transcriptFinal = "Both fixture files are readable.";

// Only closed synthetic turns. Never insert into the running thread or into a
// user profile. This ensures the production Rust catalog and cursor serve them.
export async function seedSearchTranscript(f, shard, header) {
  const records = [{ ...header, thread_id: navHistoryId, sequence: 1 }];
  const append = (turn, event, rest) => {
    records.push({
      schema_version: header.schema_version,
      thread_id: navHistoryId,
      sequence: records.length + 1,
      session_id: "fixture-search-session",
      turn_id: turn,
      event,
      ...rest,
    });
  };
  for (let i = 1; i <= 70; i++) {
    append(i, "turn_started", {});
    append(i, "user_message", {
      content:
        i === 1
          ? navHistoryTitle
          : i === 2
            ? navEarlierWord
            : i === 63
              ? "First " + navSearchWord
              : "Historic question " + i,
    });
    if (i === 69) {
      append(i, "function_call_batch", {
        calls: [
          {
            call_id: 1,
            provider_call_id: "fixture-stored-read",
            tool_name: "read_file",
            arguments: JSON.stringify({ path: navToolArgMarker }),
          },
        ],
      });
      append(i, "function_call_output", {
        call_id: 1,
        content: navToolOutputMarker,
        is_error: false,
      });
    }
    append(i, "assistant_message_committed", {
      content: i === 69 ? "Second " + navSearchWord : "Historic reply " + i,
    });
    append(i, "turn_completed", {});
  }
  const target = path.join(
    f.home,
    ".clew",
    "threads",
    shard,
    navHistoryId + ".jsonl",
  );
  await writeFile(
    target,
    records.map((x) => JSON.stringify(x)).join("\n") + "\n",
    { flag: "wx" },
  );
}
export const beforeText = "Before independent review.\n";
export const afterText = "After independent review.\n";

export async function newFixture({
  scriptTurn,
  scriptCompact,
  scriptTitle,
} = {}) {
  const root = await realpath(
    await mkdtemp(path.join(process.env.CLEW_QA_TMPDIR || tmpdir(), "cba-qa-")),
  );
  const home = path.join(root, "home"),
    repo = path.join(root, "demo-repo"),
    userData = path.join(root, "app-state");
  let permit, advanceNavigation, finishNavigation, finishTranscript;
  const streamGate = new Promise((resolve) => {
    permit = resolve;
  });
  const navAdvance = new Promise((resolve) => {
    advanceNavigation = resolve;
  });
  const navFinish = new Promise((resolve) => {
    finishNavigation = resolve;
  });
  const transcriptFinish = new Promise((resolve) => {
    finishTranscript = resolve;
  });
  const seen = [],
    titleSeen = [],
    errors = [],
    metrics = { streamBytes: 0 };
  let server;
  const clean = async () => {
    permit();
    advanceNavigation();
    finishNavigation();
    finishTranscript();
    if (server) {
      server.closeAllConnections?.();
      await new Promise((resolve) => server.close(resolve));
    }
    await rm(root, { recursive: true, force: true });
  };
  try {
    for (const dir of [repo, userData, path.join(home, ".clew")])
      await mkdir(dir, { recursive: true });
    // Existing UI fixtures target Chinese copy; actual language cases override
    // this isolated shared preference, never production fallback or user state.
    await writeFile(
      path.join(home, ".clew", "settings.json"),
      JSON.stringify({ schema_version: 1, ui: { language: "zh-Hans" } }),
    );
    const env = {
      PATH: process.env.PATH,
      HOME: home,
      USERPROFILE: home,
      LOCALAPPDATA: home,
      APPDATA: userData,
      XDG_DATA_HOME: home,
      XDG_CONFIG_HOME: userData,
      TMPDIR: root,
      LANG: "en_US.UTF-8",
      TERM: "xterm-256color",
      NO_PROXY: "127.0.0.1",
      no_proxy: "127.0.0.1",
      GIT_CONFIG_NOSYSTEM: "1",
      GIT_CONFIG_GLOBAL: path.join(root, "no-global-git-config"),
      GIT_TERMINAL_PROMPT: "0",
    };
    if (process.platform === "win32")
      Object.assign(env, {
        SYSTEMROOT: process.env.SYSTEMROOT,
        TEMP: root,
        TMP: root,
      });
    const worktree = path.join(root, "demo-linked-tree");
    const git = (...args) =>
      execFileSync("git", args, {
        cwd: repo,
        env,
        encoding: "utf8",
        stdio: ["ignore", "pipe", "pipe"],
      });
    git("init", "-q");
    git("config", "--local", "core.autocrlf", "false");
    await writeFile(path.join(repo, "review.txt"), beforeText);
    await writeFile(path.join(repo, "denied.txt"), beforeText);
    git("add", "review.txt", "denied.txt");
    git(
      "-c",
      "user.name=Clew QA",
      "-c",
      "user.email=qa@example.invalid",
      "commit",
      "-qm",
      "Independent QA baseline",
    );
    await mkdir(path.join(repo, ".agents", "skills", "qa-workflow"), {
      recursive: true,
    });
    await writeFile(
      path.join(repo, ".agents", "skills", "qa-workflow", "SKILL.md"),
      "---\nname: qa-workflow\ndescription: A deterministic synthetic workflow.\n---\n# QA workflow\nFixture text.\n",
    );
    git("add", ".agents");
    git(
      "-c",
      "user.name=Clew QA",
      "-c",
      "user.email=qa@example.invalid",
      "commit",
      "-qm",
      "Synthetic project skill",
    );
    git("worktree", "add", "-q", "-b", "qa-linked", worktree, "HEAD");
    await writeFile(
      path.join(repo, "untracked-large.txt"),
      Array.from(
        { length: 9000 },
        (_, i) => "Independent diff row " + i + " " + "x".repeat(40),
      ).join("\n") + "\n",
    );
    server = createServer(async (req, res) => {
      try {
        assert.equal(req.headers.authorization, undefined);
        assert(req.socket.remoteAddress === "127.0.0.1");
        if (req.url === "/v1/models") {
          res.setHeader("Content-Type", "application/json");
          res.end(
            JSON.stringify({
              object: "list",
              data: [{ id: "qa-model", object: "model", owned_by: "fixture" }],
            }),
          );
          return;
        }
        assert.equal(req.method, "POST");
        assert.equal(req.url, "/v1/chat/completions");
        let buf = "";
        for await (const b of req) {
          buf += b;
          assert(buf.length < 8 * 1024 * 1024);
        }
        const body = JSON.parse(buf);
        const msgs = body.messages;
        const user = msgs.findLast((x) => x.role === "user")?.content || "";
        const toolReply = msgs.at(-1)?.role === "tool";
        const titleRequest = msgs.some(
          (m) =>
            (m.role === "system" || m.role === "developer") &&
            typeof m.content === "string" &&
            m.content.startsWith("Name this code research conversation."),
        );
        if (titleRequest) titleSeen.push({ body, user });
        else
          seen.push({
            user,
            toolReply,
            ...(user === modelProbeQuestion ? { model: body.model } : {}),
          });
        if (
          !titleRequest &&
          (!body.tools || body.tools.length === 0) &&
          (await scriptCompact?.({ body, res }))
        )
          return;
        if (body.stream === false) {
          res.writeHead(200, { "Content-Type": "application/json" });
          res.end(
            JSON.stringify({
              id: "qa-compact",
              object: "chat.completion",
              created: 1,
              model: "qa-model",
              choices: [
                {
                  index: 0,
                  message: {
                    role: "assistant",
                    content:
                      "Retained synthetic QA context: desktop parity checks.",
                  },
                  finish_reason: "stop",
                },
              ],
            }),
          );
          return;
        }
        res.writeHead(200, {
          "Content-Type": "text/event-stream",
          "Cache-Control": "no-cache",
        });
        const emit = (delta, finish_reason = null) =>
          res.write(
            "data: " +
              JSON.stringify({
                id: "qa",
                object: "chat.completion.chunk",
                created: 1,
                model: "qa-model",
                choices: [{ index: 0, delta, finish_reason }],
              }) +
              "\n\n",
          );
        if (titleRequest) {
          // Deliberately leave existing fixtures' fallback titles alone unless
          // they explicitly provide a valid auxiliary result. Account for the
          // call separately from regular synthesis, compaction and tools.
          if (!(await scriptTitle?.({ body, msgs, user, emit })))
            emit(
              {
                role: "assistant",
                content: "No title returned by this fixture.",
              },
              "stop",
            );
          res.write("data: [DONE]\n\n");
          res.end();
          return;
        }
        if (await scriptTurn?.({ body, msgs, user, toolReply, emit })) {
          res.write("data: [DONE]\n\n");
          res.end();
          return;
        }
        if ((user === question || user === deniedQuestion) && !toolReply) {
          const patch =
            "*** Begin Patch\n*** Update File: " +
            (user === question ? "review.txt" : "denied.txt") +
            "\n@@\n-Before independent review.\n+After independent review.\n*** End Patch";
          emit(
            {
              role: "assistant",
              tool_calls: [
                {
                  index: 0,
                  id: "qa-patch",
                  type: "function",
                  function: {
                    name: "apply_patch",
                    arguments: JSON.stringify({ patch }),
                  },
                },
              ],
            },
            "tool_calls",
          );
        } else if (user === transcriptQuestion) {
          if (!toolReply) {
            emit({ role: "assistant", content: transcriptProgress });
            emit(
              {
                tool_calls: ["review.txt", "denied.txt"].map((file, index) => ({
                  index,
                  id: "qa-transcript-read-" + index,
                  type: "function",
                  function: {
                    name: "read_file",
                    arguments: JSON.stringify({
                      path: file,
                      start_line: 1,
                      end_line: 1,
                    }),
                  },
                })),
              },
              "tool_calls",
            );
          } else {
            await transcriptFinish;
            if (res.destroyed) return;
            emit(
              {
                role: "assistant",
                content: `**${transcriptFinal}**\n\n1. Read the existing files.\n2. No files were changed.`,
              },
              "stop",
            );
          }
        } else if (user === navStreamQuestion) {
          const paragraphs = (label, count) =>
            Array.from({ length: count }, (_, i) => label + " " + i).join(
              "\n\n",
            );
          emit({
            role: "assistant",
            content: paragraphs("NAVSTREAMFIRST", 24),
          });
          await navAdvance;
          if (res.destroyed) return;
          emit({ content: "\n\n" + paragraphs("NAVSTREAMMORE", 24) });
          await navFinish;
          if (res.destroyed) return;
          emit({ content: "\n\nNAVSTREAMFINISHED." }, "stop");
        } else if (user === modelProbeQuestion) {
          emit({ role: "assistant", content: "391" }, "stop");
        } else if (user === usageQuestion) {
          emit(
            { role: "assistant", content: "QA metered response complete." },
            "stop",
          );
          res.write(
            "data: " +
              JSON.stringify({
                id: "qa",
                object: "chat.completion.chunk",
                model: "qa-model",
                choices: [],
                usage: {
                  prompt_tokens: 137,
                  completion_tokens: 17,
                  total_tokens: 154,
                  prompt_tokens_details: { cached_tokens: 31 },
                },
              }) +
              "\n\n",
          );
        } else if (user === longQuestion) {
          const initial =
            "QA stream is active.\n" +
            "Background stream fixture row; do not block independent projects.\n".repeat(
              1024,
            );
          metrics.streamBytes += Buffer.byteLength(initial);
          emit({ role: "assistant", content: initial });
          const timer = setInterval(() => {
            if (!res.destroyed) {
              const content = "Live cursor test. ".repeat(64);
              metrics.streamBytes += Buffer.byteLength(content);
              emit({ content });
            }
          }, 40);
          await streamGate;
          clearInterval(timer);
          if (res.destroyed) return;
          emit({ content: " QA stream finished." }, "stop");
        } else {
          emit(
            {
              role: "assistant",
              content:
                user === nextQuestion
                  ? "QA: second session complete."
                  : receipt,
            },
            "stop",
          );
        }
        res.end("data: [DONE]\n\n");
      } catch (e) {
        errors.push(e.message);
        if (!res.headersSent) res.writeHead(500);
        res.end();
      }
    });
    await new Promise((ok, bad) => {
      server.once("error", bad);
      server.listen(0, "127.0.0.1", ok);
    });
    // A real read-only path asks the existing broker about the exact proposed patch.
    const config = {
      permissions: {
        mode: "ask",
        readonly: [
          path.join(repo, "review.txt"),
          path.join(repo, "denied.txt"),
        ],
        include_temp: false,
      },
      models: {
        default_profile: "qa",
        services: {
          qa: {
            base_url: "http://127.0.0.1:" + server.address().port + "/v1",
            auth: { type: "none" },
          },
        },
        profiles: {
          qa: {
            service: "qa",
            model: "qa-model",
            protocol: "chat_completions",
            context_window_tokens: 65536,
            max_output_tokens: 1024,
            output_reserve_tokens: 1024,
            compact_threshold_tokens: 40960,
            connect_timeout_seconds: 4,
            wait_notice_seconds: 5,
            read_timeout_seconds: 90,
            request_deadline_seconds: 120,
          },
        },
      },
    };
    config.models.profiles["qa-alternate"] = { ...config.models.profiles.qa };
    await writeFile(
      path.join(home, ".clew", "config.json"),
      JSON.stringify(config),
    );
    return {
      root,
      home,
      repo,
      worktree,
      userData,
      env,
      git,
      seen,
      titleSeen,
      errors,
      metrics,
      releaseStream: permit,
      advanceNavigationStream: advanceNavigation,
      finishNavigationStream: finishNavigation,
      finishTranscript,
      clean,
    };
  } catch (error) {
    await clean();
    throw error;
  }
}
