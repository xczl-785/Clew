import { useEffect, useState } from "react";
import { ShieldCheck } from "lucide-react";
import type { VerifyAction, VerifyView } from "../shared";
import { Button, Card, Switch, Textarea, Disclosure, DisclosureTrigger, DisclosureContent, Dialog, DialogContent, DialogTitle } from "./ui";
import { useI18n } from "./i18n";
export function VerificationSettings({ projectId, thread = "" }: { projectId?: string; thread?: string }) {
  const t = useI18n();
  const [view, setView] = useState<VerifyView>(); const [error, setError] = useState(""); const [busy,setBusy]=useState(false);
  const [drafts,setDrafts]=useState<Record<string,string>>({});
  async function load(change?: VerifyAction) {
    if (!projectId) return; setBusy(true);setError("");
    try {const next=await window.clew.verification(projectId,thread,change);setView(next);setDrafts(Object.fromEntries(next.sources.map(s=>[s.layer,s.exists ? s.content : JSON.stringify(s.layer === "project" ? {} : {enabled:false,commands:[],maxRetries:2,review:false,reviewMaxRetries:1},null,2)])));}catch(e){setError(String(e));}finally{setBusy(false);}
  }
  useEffect(()=>{void load();},[projectId,thread]);
  if(!projectId)return <p>{t("先打开工作区。","Open a workspace first.","先開啟工作區。")}</p>;
  return <section className="grid gap-3" data-testid="verification-settings">
    <p className="text-sm text-muted">{t("默认关闭。只验证本轮真实文件改动；失败不会回滚代码。命令沿用现有权限，项目配置仅覆盖明确填写的字段，未填字段继承全局；变更须重新信任。","Off by default. Checks run only for real changes and never roll back your code. Existing command permissions apply; project settings override only supplied fields, and changes require new trust.","預設關閉。僅驗證實際檔案變更，失敗不回滾；命令沿用既有權限，專案配置僅覆蓋明確填寫的欄位，未填欄位繼承全域；變更須重新信任。")}</p>
    {error&&<p role="alert" className="text-danger">{error}</p>}
    <Button variant="secondary" disabled={busy} onClick={()=>void load()}>{t("刷新","Refresh","重新整理")}</Button>
    {view&&thread&&<Card className="grid gap-3 p-3"><label className="flex items-center gap-2"><Switch disabled={busy} checked={view.config.enabled} onCheckedChange={enabled=>void load({action:"session",enabled})}/>{t("本会话交付验证","Verify this conversation","本會話交付驗證")}</label><label className="flex items-center gap-2"><Switch disabled={busy} checked={view.config.review} onCheckedChange={review=>void load({action:"session",review})}/>{t("独立只读 Diff 审查（会调用模型）","Independent read-only diff review (uses a model)","獨立唯讀 Diff 審查（會呼叫模型）")}</label></Card>}
    {view?.sources.map(source=><Card key={source.layer} className="grid gap-2 p-3"><strong>{source.layer} · {source.trusted?t("已信任","Trusted","已信任"):t("待信任","Review required","待信任")}</strong><p className="break-all text-xs text-muted">{source.path}</p>{source.problem&&<p role="alert">{source.problem}</p>}<Textarea aria-label={`${source.layer} verification configuration`} rows={8} value={drafts[source.layer]||""} onChange={e=>setDrafts({...drafts,[source.layer]:e.target.value})}/><p className="break-all text-xs">SHA-256: {source.hash}</p><div className="flex flex-wrap gap-2"><Button disabled={busy} onClick={()=>void load({action:"save",layer:source.layer,hash:source.hash,content:drafts[source.layer]})}>{t("保存配置","Save configuration","儲存配置")}</Button>{source.layer!=="global"&&source.exists&&<Button variant="secondary" disabled={busy||!!source.problem} onClick={()=>void load(source.trusted?{action:"revoke",layer:source.layer}:{action:"trust",layer:source.layer,hash:source.hash})}>{source.trusted?t("撤销信任","Revoke trust","撤銷信任"):t("已审阅，信任此内容","Reviewed: trust this content","已審閱，信任此內容")}</Button>}</div></Card>)}
    {view&&view.suggestions.length>0&&<Card className="grid gap-2 p-3"><strong>{t("建议命令（不会自动执行）","Suggested checks (not run automatically)","建議命令（不會自動執行）")}</strong>{view.suggestions.map(s=><Button key={s.command} variant="secondary" disabled={busy} onClick={()=>{setDrafts({...drafts,global:JSON.stringify({...view.config,commands:[s]},null,2)});setError(t("已填入全局草稿，请核对并保存。","Added to global draft. Review and save.","已填入全域草稿，請核對並儲存。"));}}>{s.command} · {s.timeout}s</Button>)}</Card>}
    {view&&<Disclosure><DisclosureTrigger>{t("最近验证证据","Recent verification evidence","最近驗證證據")}</DisclosureTrigger><DisclosureContent><pre className="max-h-80 overflow-auto whitespace-pre-wrap break-all text-xs">{JSON.stringify(view.evidence,null,2)}</pre></DisclosureContent></Disclosure>}
  </section>;
}
export function VerificationControl({projectId,thread}:{projectId:string;thread:string}){
 const t=useI18n();const [open,setOpen]=useState(false);
 return <><Button variant="ghost" onClick={()=>setOpen(true)} title={t("交付验证","Delivery verification","交付驗證")}><ShieldCheck size={16}/></Button><Dialog open={open} onOpenChange={setOpen}><DialogContent className="max-w-2xl max-h-[85vh] overflow-auto"><DialogTitle>{t("交付验证","Delivery verification","交付驗證")}</DialogTitle><VerificationSettings projectId={projectId} thread={thread}/></DialogContent></Dialog></>;
}
