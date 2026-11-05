# 网页检索 P0：Parallel 匿名服务验证

2026-11-05，按用户批准的[计划](web-retrieval/implementation-plan.md)执行。本文是固定调用样本证据，不是所有站点/未来服务效果保证。当前阶段只看 [STATUS](../STATUS.md)。

## 结果

P0通过：匿名协商、搜索、三类正文及失败反馈可用于后续最小接入。未使用模型凭据、申请key或付费；无429。Parallel probe与官方原文核对由两个subagent独立执行。普通工具沙箱首次拒绝网络后，按已授权公开样本访问使用require_escalated执行，未绕过权限。

Endpoint为 `https://mcp.parallel.ai/mcp?tools=web_search,web_fetch`。初始化HTTP200、initialized通知202、list_tools200，协商MCP `2025-11-25`，实际仅有web_search/web_fetch。

一次搜索得到10条结果，Python3.14目标官方页首位。一次三URL批量抓取响应241,356字节，既有content也有structuredContent，含逐项url/title/publish_date/excerpts/full_content/acquired_at。未截断原始回执保存为开发样本；产品正文缓存仍按计划只在会话内存中。

| URL样本 | 服务正文字符/行数 | 核验 |
| --- | --- | --- |
| Parallel MCP quickstart | 22,023 / 377 | 含后半页配置及旧Search/Task MCP迁移正文 |
| Python3.14 asyncio-task | 56,472 / 1,441 | 包含前中后章节、超时和取消语义及末尾正文；Markdown转义不算缺字 |
| OpenCode固定commit webfetch.ts | 9,767 / 240，含包装 | 提取227行TypeScript与固定commit官方源码规范换行后逐字一致，SHA-256相同 |

GitHub blob原URL成功，不用raw访问冒充。原文核对另外下载了官方raw并与本地固定commit比对。

失败URL返回HTTP200、MCP isError=false，但structuredContent.results为空，errors报告http_error/404。因此客户端必须检查逐URL错误，不能只按HTTP/isError判断抓取成功。

## 接入边界

- 没有统一truncated/complete字段；本次证明样本前中后覆盖，不能自动给任意正文标记完整。保留unknown及warnings。
- acquired_at为UTC天粒度；Python内容来自前一天，即使allow_live_fetch=true也不承诺每次实时抓取。
- 不提供objective/search_queries的全文请求有“建议提供以改善excerpt”警告；full_content仍取得并独立核验，警告保留。
- 已停止额外调用；后续真实服务/模型验收分别记录。

原始证据位于本地 `.scratch/web-probe/parallel/` 的RESULTS.md、summary.json、probe.py及每次request/body/decoded/metadata，官方参考在 `.scratch/web-probe/reference/`。这些开发样本不提交凭据/会话cookie或大段第三方源码，也不成为运行依赖；本记录保存复核结论，原始临时文件在其他机器可能不存在。
