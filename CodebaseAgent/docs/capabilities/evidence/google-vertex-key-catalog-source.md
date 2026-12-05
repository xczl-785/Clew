# Vertex 原生模型公共目录资料

本页只解释公共数据的出处、可复现更新和覆盖边界；配置保存、目录任务、缓存、选型与失败处理由[模型服务契约](../../contracts/MODEL_SERVICE_CONTRACT.md)拥有。

## 资料与身份不是一回事

`assets/google-vertex-key-catalog.json` 是 Google 官方型号页的离线事实快照，供现有 `CatalogModel` 管线使用。`version` 由核对日和模型事实/来源摘要生成；每行保存官方页面、下载字节 SHA-256、原生模型 ID、显示名称、型号页的 Model availability 地点、context/output 上限。它不是某个项目、API Key 或 ADC 身份的权限枚举，不是 Model Garden 全量清单，也不创建另一组配置。

Google [认证文档](https://docs.cloud.google.com/gemini-enterprise-agent-platform/machine-learning/authentication#api-keys)明确列出的 API Key 方法为 `generateContent` 和 `streamGenerateContent`。本数据不以有 Key 就能列出所有 publisher models 为前提，不向第三方发送 Key，不在读取配置/打开下拉时联网。资料中的位置表示型号有这条官方路由，不代表该项目具有配额、计费或 Provisioned Throughput；例如 3.5 Flash 部分单区域只有 PT，Standard PayGo 列表较短。真实请求仍由现有适配器和错误反馈决定。

## 2026-12-05 核对范围

| 型号资料 | 本次纳入依据 |
|---|---|
| [3.8 Flash](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/3-8-flash) | 原生文本输入/输出、GenerateContent、Function calling、global/us/eu 和页面列出的单区域 |
| [3.5 Flash](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/3-5-flash) | 同上，保留其自己的地点，不用 Developer 的别名/退役状态替代 Vertex |
| [3.5 Flash-Lite](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/3-5-flash-lite) | 原生文本与工具、独立的 global/us/eu/asia-south1 范围 |
| [3.1 Flash-Lite](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/3-1-flash-lite) | 官方 GA，原生文本与工具、global/us/eu |
| [3.1 Pro Preview](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/3-1-pro) | 官方当前公开预览，原生文本与工具、global；显示名保留 Preview |
| [3 Flash Preview](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/3-flash) | 官方当前公开预览，原生文本与工具、global；显示名保留 Preview |

候选搜集还对照了 [Models.dev 的 Vertex 目录，固定 b65289972e4eb3638d1f877368e393de480d066c](https://github.com/anomalyco/models.dev/tree/b65289972e4eb3638d1f877368e393de480d066c/providers/google-vertex/models) 与其 `api.generate-content` 记录，但本快照的成员、地点和容量直接取自上述 Google 官方页面，没有导入第三方价格、推理档位或推断能力。

没有为了数量纳入其他协议的伙伴模型、embedding、Live、TTS、图像/视频生成专用接口。3.6 Flash 的官方页明确新/非活跃项目不能接入；3.7 Flash 已宣布近期退役，不作为新接入推荐目录，既有手填配置仍由现有生命周期保留。Gemini 4 的长输出分段与各型号的企业准入需与实际 adapter 行为单独对齐，未用一个 `gemini-*` 前缀当作已经支持全部的证据。普通 GenerateContent 的单段支持与长 decode 是不同问题，不据此宣称 Gemini 4 无法调用。

页面标注的数据许可为 [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)，来源归 Google；此处仅整理事实字段并进行格式转换，不复制页面叙述或样例实现。Models.dev 仅作候选发现参考，其现有 MIT 许可证见 `third_party/models-dev/LICENSE`。

## 可复现维护

在 `CodebaseAgent` 目录：

```sh
# 对已记录的官方页面重新抓取，生成待审阅的数据变更；不改 Rust/界面代码。
python3 scripts/update-vertex-key-catalog.py --review-date YYYY-MM-DD

# 新型号只增加资料来源，不修改产品中的枚举/数量上限。
python3 scripts/update-vertex-key-catalog.py \
  --add-source https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/gemini/NEW-MODEL \
  --review-date YYYY-MM-DD

# 从已归档的原始官方 HTML 精确复现本次快照（文件名为 URL 末段 + .html）。
python3 scripts/update-vertex-key-catalog.py --source-dir PATH_TO_ARCHIVE \
  --review-date 2026-12-05 --check
```

脚本不接收密钥，不读取 CBA 配置。HTTP 仅访问公开的 Google 官方文档；未知格式、缺少原生文本/工具/GenerateContent 证据、重复 ID 或退役声明导致更新失败，不覆盖旧快照。添加新页面后须审阅协议、生命周期、地点和单次请求上限，跑目录解析与真实请求形状测试；脚本成功不等于实际账号可用。模型数没有写死，公共列表的新增/替换通过同一目录加载与缓存验收。

当前未使用真实 Google 凭据或调用模型。原始页面只留在本次隔离验证证据目录，不作为产品运行资源发布；`source_sha256` 可核对归档与快照。
