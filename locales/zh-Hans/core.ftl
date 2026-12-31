settings-title = 设置

settings-permission-title = 新对话默认权限
settings-permission-hint = 保存全局初值。显式选择和本进程临时默认优先；已有对话保持自身权限。
settings-permission-saved = 已保存全局初值：{ $mode }。显式选择和本进程临时默认仍优先；已有对话不变。
settings-permission-full-warning = 将所有权限保存为新对话的全局初值？此模式关闭命令沙箱并允许联网，命令不再受沙箱文件限制（包括应用文件保护）；受控文件工具保留自身范围，显式 forbidden、prompt 规则仍拒绝命令，操作系统账户权限仍然有效。已有对话、显式选择和本进程临时默认保持不变。

settings-language-title = 界面语言

settings-follow-system = 跟随系统

settings-current = 当前：{ $language }

settings-source = 来源：{ $source }

settings-help = ↑↓ 选择 · Enter 保存 · Esc 返回 · Ctrl+R 重载

settings-save-failed = 保存失败：{ $reason }

settings-conflict = 其他实例已修改设置，请重新加载后保存；当前选择已保留。

settings-invalid = 设置无法读取或版本不兼容。原文件已保留；可用 --lang 指定本次语言。

settings-write-protected = 此处无法写入设置，请检查权限，并将应用数据保存在只读仓库之外。

settings-write-failed = 设置保存失败，原选择未改变。

language-invalid = 不支持的语言：{ $language }。请选择 { $choices }。

language-invalid-env = CLEW_LANG 无效，改用已保存的偏好或系统语言。

language-source-command = 启动参数

language-source-environment = 环境变量

language-source-settings = 已保存偏好

language-source-system = 系统

language-source-selection = 本次选择

language-command-help = 打开应用设置

language-direct-help = 选择界面语言

elapsed-under-second = 耗时不足 1 秒

elapsed-seconds = 耗时 { $seconds } 秒

elapsed-minutes = 耗时 { $minutes } 分 { $seconds } 秒

generic-display-error = 此消息暂时无法显示（L10N）。

role-user = 你

role-agent = 助手

role-system = 系统

role-error = 错误

language-prefix-value-required = { $flag } 缺少参数值。

language-prefix-conflict = { $flag } 的参数值互相冲突。
