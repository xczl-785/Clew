# Command-line messages; placeholders are raw diagnostic details.
cli-data-unavailable = 本地数据目录不可用
cli-config-required = 本地数据目录不可用；请通过 --config 指定配置文件
cli-logging-unavailable = 诊断日志不可用：{ $reason }
cli-logging-timeout = 诊断日志关闭超时，最后的记录和健康摘要可能缺失
cli-logging-health = 诊断日志：丢弃 { $dropped }，写入失败 { $writes }，维护失败 { $maintenance }，超长 { $oversized }，争用丢弃 { $contention }
cli-config-invalid = 应用配置无效 { $path }：{ $error }
cli-thread-recovery = 会话恢复失败：{ $error }
cli-subagent-managed = 子 Agent 记录由父会话管理，不能作为普通用户会话打开
cli-repository-binding = 仓库绑定失败：{ $error }
cli-catalog-failed = 会话目录不可用：{ $error }
cli-no-model = 未选择模型
cli-thread-usage = 用法：clew thread <create|show|compact> --state <thread.jsonl> [--repo <repository-root> | --summary-file <summary.md>]
    clew thread list --repo <repository-root> [--archived]
    clew thread <archive|restore> --id <conversation-id>
cli-thread-archived = 此对话已归档。请先运行 clew thread restore --id <conversation-id>，再继续对话。
cli-thread-managed-id = --id 需要完整受管对话 ID，不支持文件路径
cli-archive-active = 此对话正在另一个进程中打开。请先关闭该会话，再归档或恢复。
cli-thread-option = 未知会话选项：{ $option }
cli-summary-compact-only = --summary-file 仅适用于 thread compact
cli-thread-create = 会话创建失败：{ $error }
cli-thread-show-options = thread show 不接受 --repo 或 --summary-file
cli-thread-inspect = 会话检查失败：{ $error }
cli-repo-create-only = --repo 仅适用于 thread create
cli-summary-read = 无法读取压缩摘要：{ $error }
cli-thread-compact = 会话压缩失败：{ $error }
cli-thread-action = 会话命令必须为 create、show、compact、list、archive 或 restore
cli-command-retired = { $command } 命令已移除；请使用 clew 进入交互会话
cli-command-unknown = 未知命令；请使用 clew [tui]、thread、config、mcp 或 logs
cli-config-value = --config 需要文件路径
cli-profile-value = --profile 需要模型配置名称
cli-repo-value = --repo 需要仓库根目录
cli-resume-value = --resume 需要对话 ID
cli-resume-invalid = --resume 需要完整对话 ID，不支持文件路径
cli-resume-not-found = 找不到对话 ID：{ $id }
cli-resume-ambiguous = 对话 ID 存在重名，无法确定目标：{ $id }
cli-option-unknown = 未知选项：{ $option }
cli-target-repeated = 启动目标选项只能指定一次：{ $option }
cli-binding-exclusive = --repo 与 --resume 不能同时使用
cli-interactive-question = 请在交互界面中输入问题，移除命令末尾的问题文本
cli-config-usage = 用法：clew config <path|restore> [--config <file>] [--repo <read-only-root>]
cli-config-restored = 应用配置已恢复：{ $path }
cli-logging-inside-workspace = 日志目录位于所选工作区内，已停用诊断日志。
cli-workspace-contains-data = 所选工作区包含 Clew 的数据目录。请先进入具体项目目录再运行 clew，或使用 clew --repo "<项目目录>"。

# MCP 命令；保留命令名称、参数和机器可读字段。
cli-mcp-usage = 用法：clew mcp [--config PATH] [--repo DIR] <命令>
    list [--json]
    add ID --url URL [--oauth [--issuer URL] [--client-id ID]]
    add ID [--cwd RELATIVE_DIR] [--env-var NAME]... -- ABSOLUTE_PROGRAM [ARG]...
    check ID [--json]
    login ID | logout ID
    set-tools ID TOOL... | set-tools ID --clear
    set-resources ID allow|deny
    enable ID | disable ID | remove ID
    保存不会启动服务。检查只发现工具，不会调用工具。
cli-mcp-workspace-unavailable = 无法打开 MCP 工作区。请用 --repo 选择可用的项目文件夹。
cli-mcp-config-path-unavailable = 无法确定 MCP 配置文件的位置。
cli-mcp-settings-error =
    { $code ->
        [mcp_tools_required] 启用前请用 set-tools 选择工具，或用 set-resources 允许读取资源。
        [mcp_stop_before_revoking] 请先停用服务，再移除最后一项授权。
        [version_conflict] 其他客户端已修改配置。请重新读取后再试。
        [mcp_server_exists] 已有同一 ID 的服务配置。
        [mcp_server_not_found] 找不到该 ID 对应的已保存服务。
        [invalid_mcp_edit] 请检查服务字段和允许的工具名称。
        [invalid_configuration] 当前配置无效，未修改原文件。
        [busy] 其他客户端正在保存配置。请等待保存结束后重试。
        [protected_path] 请使用所选工作区之外的可信配置文件。
        [mcp_policy_unavailable] 无法确定受限的工作区权限。
       *[other] 未能完成 MCP 设置操作。
    }（{ $code }）
cli-mcp-format-error = 无法将 MCP 结果转换为 JSON。
cli-mcp-empty = 尚未配置 MCP 服务。
cli-mcp-local-program = 本地程序
cli-mcp-list-entry =
    { $id }（{ $transport }）· { $destination } · { $state ->
        [enabled] 已启用
       *[disabled] 未启用
    } · 未检查 · 已选工具：{ $count } · 资源访问: { $resources ->
        [allowed] 配置允许
       *[denied] 配置拒绝
    }
cli-mcp-list-discovery =
    { $id }（{ $transport }）· { $destination } · { $state ->
        [enabled] 已启用
       *[disabled] 未启用
    } · 未检查 · 自动发现可用工具（已排除 { $count } 项） · 资源访问: { $resources ->
        [allowed] 配置允许
       *[denied] 配置拒绝
    }
cli-mcp-cancel-handler-unavailable = 无法准备取消操作，未开始 MCP 检查。
cli-mcp-check-summary =
    检查：{ $status ->
        [available] 可用
        [unsupported-platform] 当前平台不支持
        [policy-denied] 未获权限允许
        [cancelled] 已取消
       *[unavailable] 不可用
    }；清理：{ $cleanup ->
        [reclaimed] 已回收进程组
        [closed] 已关闭连接
        [not-started] 未启动
       *[unconfirmed] 未能确认
    }。
cli-mcp-check-reason = 原因：{ $code }
cli-mcp-check-tools = 发现工具：{ $count }。未调用工具，也未更改配置。
cli-mcp-check-resources =
    资源能力: { $declaration ->
        [advertised] 服务已声明
       *[not-advertised] 服务未声明
    }. 本次检查未列出或读取资源。
cli-mcp-check-duplicate-name = { $name }（工具名称重复）
cli-mcp-check-unsupported-schema = { $name }（不支持此参数结构）
cli-mcp-check-no-availability = 本次检查未能确认服务可用。
cli-mcp-settings-saved =
    { $action ->
        [add] 配置已保存，服务未启用、未检查。
        [set-tools] 工具选择已保存，未检查或启动服务。
        [set-resources] 资源访问设置已保存。未检查或启动服务。
        [enable] 已在配置中启用，未检查或启动服务。
        [disable] 已在配置中停用，保留服务定义和工具选择。
       *[remove] 已从配置中移除服务定义。
    }
