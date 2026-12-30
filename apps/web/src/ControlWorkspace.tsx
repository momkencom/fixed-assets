import { useEffect, useMemo, useState, type FormEvent } from "react";
import { ClipboardCheck, ScanLine, Scale, FileSearch, RefreshCw, Plus, CheckCircle2 } from "lucide-react";

type Asset = { id: string; asset_tag: string; name: string; status: string };
type Branch = { id: string; legal_entity_id: string; code: string; name: string };
type Period = { id: string; legal_entity_id: string; code: string; starts_on: string; ends_on: string; status: string };
type Campaign = { id: string; legal_entity_id: string; code: string; name: string; branch_id: string; status: string; created_at: string; started_at: string | null; completed_at: string | null };
type Scan = { id: string; client_event_id: string; raw_identifier: string; asset_id: string | null; scan_status: string; scanned_at: string; note: string };
type Discrepancy = { id: string; asset_id: string | null; discrepancy_type: string; expected_snapshot: unknown; observed_snapshot: unknown; status: string };
type Journal = { batch: { id: string; status: string; currency: string; total_debit: string; total_credit: string; line_count: number }; lines: { id: string; line_number: number; account_id: string; debit: string; credit: string; description: string }[] };
type Reconciliation = { run: { id: string; status: string; matched_count: number; unmatched_count: number; total_difference: string }; lines: { id: string; account_id: string; currency: string; subledger_balance: string; gl_balance: string; difference: string; status: string }[] };
type AuditEvent = { id: string; actor_id: string; action: string; object_type: string; object_id: string; occurred_at: string; effective_date: string | null; correlation_reference: string | null; before_snapshot: unknown; after_snapshot: unknown };
type Props = { entityId: string; branches: Branch[]; periods: Period[]; assets: Asset[]; permissions: string[]; english: boolean };
const api = import.meta.env.VITE_API_URL ?? "";
async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const response = await fetch(api + path, { credentials: "include", ...init, headers: { ...(init.body && !(init.body instanceof FormData) ? { "Content-Type": "application/json" } : {}), ...init.headers } });
  const payload = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(payload.error ?? "Request failed");
  return payload as T;
}
function makeKey(prefix: string) { return globalThis.crypto?.randomUUID?.() ?? prefix + "-" + Date.now().toString(36); }

export default function ControlWorkspace({ entityId, branches, periods, assets, permissions, english }: Props) {
  const t = (ar: string, en: string) => english ? en : ar;
  const can = (permission: string) => permissions.includes(permission);
  const entityBranches = useMemo(() => branches.filter(b => b.legal_entity_id === entityId), [branches, entityId]);
  const entityPeriods = useMemo(() => periods.filter(p => p.legal_entity_id === entityId), [periods, entityId]);
  const [campaigns, setCampaigns] = useState<Campaign[]>([]);
  const [campaignId, setCampaignId] = useState("");
  const [campaignCode, setCampaignCode] = useState("");
  const [campaignName, setCampaignName] = useState("");
  const [campaignBranch, setCampaignBranch] = useState("");
  const [scanCode, setScanCode] = useState("");
  const [scans, setScans] = useState<Scan[]>([]);
  const [discrepancies, setDiscrepancies] = useState<Discrepancy[]>([]);
  const [scanNote, setScanNote] = useState("");
  const [custodyAsset, setCustodyAsset] = useState("");
  const [custodian, setCustodian] = useState("");
  const [custodyReason, setCustodyReason] = useState("");
  const [custodyDate, setCustodyDate] = useState("");
  const [journalSourceType, setJournalSourceType] = useState("depreciation_run");
  const [journalSourceId, setJournalSourceId] = useState("");
  const [journalBookId, setJournalBookId] = useState("");
  const [journalKey, setJournalKey] = useState(() => makeKey("journal"));
  const [journal, setJournal] = useState<Journal | null>(null);
  const [glPeriodId, setGlPeriodId] = useState("");
  const [glImportId, setGlImportId] = useState("");
  const [glSource, setGlSource] = useState("");
  const [glKey, setGlKey] = useState(() => makeKey("gl"));
  const [glLines, setGlLines] = useState('[\n  { "account_id": "ACCOUNT_UUID", "currency": "YER", "debit_balance": "100.00", "credit_balance": "0" }\n]');
  const [reconciliation, setReconciliation] = useState<Reconciliation | null>(null);
  const [auditRows, setAuditRows] = useState<AuditEvent[]>([]);
  const [auditObjectType, setAuditObjectType] = useState("");
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const activeCampaign = campaigns.find(c => c.id === campaignId);

  useEffect(() => {
    setCampaigns([]); setCampaignId(""); setScans([]); setDiscrepancies([]); setReconciliation(null); setJournal(null); setAuditRows([]);
    setCampaignBranch(entityBranches[0]?.id ?? "");
    setGlPeriodId(entityPeriods.find(p => p.status === "open")?.id ?? "");
  }, [entityId]);
  async function action(fn: () => Promise<void>) {
    setBusy(true); setError(""); setNotice("");
    try { await fn(); setNotice(t("اكتملت العملية بنجاح", "Operation completed")); }
    catch (cause) { setError(cause instanceof Error ? cause.message : t("تعذر تنفيذ العملية", "Operation failed")); }
    finally { setBusy(false); }
  }
  async function submit(event: FormEvent<HTMLFormElement>, fn: () => Promise<void>) { event.preventDefault(); await action(fn); }
  async function loadCampaign(id: string) {
    if (!id) return;
    const [scanRows, discrepancyRows] = await Promise.all([
      request<Scan[]>("/api/inventory-campaigns/" + id + "/scans"),
      request<Discrepancy[]>("/api/inventory-campaigns/" + id + "/discrepancies"),
    ]);
    setScans(scanRows); setDiscrepancies(discrepancyRows);
  }
  async function refreshAudit() {
    if (!entityId || !can("audit:read")) return;
    const query = new URLSearchParams({ legal_entity_id: entityId, limit: "100" });
    if (auditObjectType) query.set("object_type", auditObjectType);
    setAuditRows(await request<AuditEvent[]>("/api/audit-events?" + query.toString()));
  }
  async function resolveDiscrepancy(id: string) {
    await action(async () => {
      await request("/api/inventory-discrepancies/" + id + "/resolve", { method: "POST", body: JSON.stringify({ resolution: "verified", reason: "Verified by physical inventory review", evidence_reference: null }) });
      await loadCampaign(campaignId);
    });
  }
  const inventoryVisible = can("inventory:read") || can("inventory:write");
  const glVisible = can("gl:read") || can("gl:write") || can("reconciliation:write");
  if (!inventoryVisible && !glVisible && !can("audit:read")) return null;

  return <section className="control-workspace" id="controls">
    <div className="section-heading"><div><span className="eyebrow">{t("الرقابة والتأكيد", "CONTROL & ASSURANCE")}</span><h2><ClipboardCheck size={20}/>{t("العهد والجرد والتسويات والتدقيق", "Custody, inventory, GL & audit")}</h2></div></div>
    {error && <div className="error workspace-message" role="alert">{error}</div>}
    {notice && <div className="success workspace-message" role="status">{notice}</div>}
    {inventoryVisible && <section className="control-panel" aria-labelledby="inventory-title">
      <div className="control-panel-heading"><h3 id="inventory-title"><ScanLine size={18}/>{t("العهد والجرد الفعلي", "Custody & physical inventory")}</h3><span>{t("تسجيل المسح ومراجعة الفروقات", "Capture scans and review variances")}</span></div>
      <div className="operations-grid">
        {can("custody:write") && <form className="admin-card" onSubmit={e => submit(e, async () => {
          if (!custodyAsset) throw new Error(t("اختر الأصل أولاً", "Select an asset first"));
          await request("/api/assets/" + custodyAsset + "/custody", { method: "POST", body: JSON.stringify({ legal_entity_id: entityId, custodian_user_id: custodian || null, effective_date: custodyDate, reason: custodyReason, evidence_reference: null }) });
          setCustodyReason("");
        })}>
          <h4>{t("إسناد عهدة", "Assign custody")}</h4>
          <label>{t("الأصل", "Asset")}<select value={custodyAsset} onChange={e=>setCustodyAsset(e.target.value)} required><option value="">{t("اختر الأصل","Select asset")}</option>{assets.map(a=><option key={a.id} value={a.id}>{a.asset_tag} · {a.name}</option>)}</select></label>
          <label>{t("معرّف المستخدم المستلم", "Custodian user ID")}<input value={custodian} onChange={e=>setCustodian(e.target.value)} placeholder="UUID" /></label>
          <label>{t("تاريخ السريان", "Effective date")}<input type="date" value={custodyDate} onChange={e=>setCustodyDate(e.target.value)} required /></label>
          <label>{t("سبب الإسناد", "Assignment reason")}<input value={custodyReason} onChange={e=>setCustodyReason(e.target.value)} required maxLength={2000}/></label>
          <button className="primary-button" disabled={busy || !assets.length}>{t("حفظ العهدة","Save custody")}</button>
        </form>}
        {can("inventory:write") && <form className="admin-card" onSubmit={e=>submit(e,async()=>{
          const row=await request<Campaign>("/api/inventory-campaigns",{method:"POST",body:JSON.stringify({legal_entity_id:entityId,code:campaignCode,name:campaignName,branch_id:campaignBranch,location_id:null,category_id:null})});
          setCampaigns(current=>[row,...current]);setCampaignId(row.id);setCampaignCode("");setCampaignName("");setScans([]);setDiscrepancies([]);
        })}>
          <h4>{t("إنشاء حملة جرد", "Create inventory campaign")}</h4>
          <label>{t("الفرع", "Branch")}<select value={campaignBranch} onChange={e=>setCampaignBranch(e.target.value)} required><option value="">{t("اختر الفرع","Select branch")}</option>{entityBranches.map(b=><option key={b.id} value={b.id}>{b.code} · {b.name}</option>)}</select></label>
          <label>{t("رمز الحملة", "Campaign code")}<input value={campaignCode} onChange={e=>setCampaignCode(e.target.value)} required maxLength={40}/></label>
          <label>{t("اسم الحملة", "Campaign name")}<input value={campaignName} onChange={e=>setCampaignName(e.target.value)} required maxLength={200}/></label>
          <button className="primary-button" disabled={busy || !entityBranches.length}>{t("إنشاء الحملة","Create campaign")}</button>
        </form>}
      </div>
      <div className="data-card campaign-console">
        <div className="section-heading"><h4>{t("تشغيل الحملة", "Campaign operations")}</h4><div className="inline-actions">
          <select aria-label={t("الحملة الحالية","Current campaign")} value={campaignId} onChange={e=>{setCampaignId(e.target.value);void loadCampaign(e.target.value).catch(c=>setError(c instanceof Error?c.message:"Load failed"));}}><option value="">{t("اختر حملة من الجلسة الحالية","Select a campaign from this session")}</option>{campaigns.map(c=><option key={c.id} value={c.id}>{c.code} · {c.status}</option>)}</select>
          {activeCampaign?.status==="draft" && can("inventory:write") && <button className="primary-button" disabled={busy} onClick={()=>void action(async()=>{const row=await request<Campaign>("/api/inventory-campaigns/"+campaignId+"/start",{method:"POST"});setCampaigns(rows=>rows.map(c=>c.id===row.id?row:c));})}>{t("بدء الجرد","Start count")}</button>}
          {activeCampaign?.status==="active" && can("inventory:write") && <button className="primary-button" disabled={busy} onClick={()=>void action(async()=>{const row=await request<Campaign>("/api/inventory-campaigns/"+campaignId+"/complete",{method:"POST"});setCampaigns(rows=>rows.map(c=>c.id===row.id?row:c));await loadCampaign(campaignId);})}>{t("إقفال الحملة","Complete campaign")}</button>}
          <button className="secondary-button" disabled={!campaignId||busy} onClick={()=>void action(()=>loadCampaign(campaignId))}><RefreshCw size={14}/>{t("تحديث","Refresh")}</button>
        </div></div>
        {activeCampaign && <p className="field-hint">{t("الحالة: ","Status: ")}{activeCampaign.status} · {t("المعرّف: ","ID: ")}<code>{activeCampaign.id}</code></p>}
        {activeCampaign?.status==="active" && can("inventory:write") && <form className="scan-entry" onSubmit={e=>submit(e,async()=>{
          const row=await request<Scan>("/api/inventory-campaigns/"+campaignId+"/scans",{method:"POST",body:JSON.stringify({client_event_id:makeKey("scan"),raw_identifier:scanCode,observed_branch_id:campaignBranch||null,observed_location_id:null,observed_custodian_user_id:null,note:scanNote})});
          setScans(current=>[...current,row]);setScanCode("");setScanNote("");
        })}>
          <label>{t("رقم الأصل أو QR/Barcode","Asset tag or QR/barcode")}<input value={scanCode} onChange={e=>setScanCode(e.target.value)} required/></label>
          <label>{t("ملاحظة المسح","Scan note")}<input value={scanNote} onChange={e=>setScanNote(e.target.value)}/></label>
          <button className="primary-button" disabled={busy}>{t("تسجيل المسح","Capture scan")}</button>
        </form>}
        {scans.length>0 && <div className="asset-table-wrap"><table className="asset-table"><thead><tr><th>{t("المعرّف","Identifier")}</th><th>{t("الأصل","Asset")}</th><th>{t("النتيجة","Result")}</th><th>{t("الوقت","Scanned at")}</th></tr></thead><tbody>{scans.map(s=><tr key={s.id}><td>{s.raw_identifier}</td><td>{assets.find(a=>a.id===s.asset_id)?.asset_tag??s.asset_id??"—"}</td><td>{s.scan_status}</td><td>{new Date(s.scanned_at).toLocaleString(english?"en":"ar")}</td></tr>)}</tbody></table></div>}
        {discrepancies.length>0 && <div className="asset-table-wrap"><table className="asset-table"><thead><tr><th>{t("نوع الفرق","Variance")}</th><th>{t("الأصل","Asset")}</th><th>{t("الحالة","Status")}</th><th>{t("الإجراء","Action")}</th></tr></thead><tbody>{discrepancies.map(d=><tr key={d.id}><td>{d.discrepancy_type}</td><td>{assets.find(a=>a.id===d.asset_id)?.asset_tag??d.asset_id??"—"}</td><td>{d.status}</td><td>{d.status==="open"&&can("inventory:resolve")?<button className="text-button" onClick={()=>void resolveDiscrepancy(d.id)}>{t("تأكيد المراجعة","Resolve review")}</button>:"—"}</td></tr>)}</tbody></table></div>}
        {!scans.length && !discrepancies.length && <p className="empty-state">{t("لا توجد عمليات مسح أو فروقات محمّلة لهذه الحملة.", "No scans or variances loaded for this campaign.")}</p>}
      </div>
    </section>}
    {glVisible && <section className="control-panel" aria-labelledby="gl-title">
      <div className="control-panel-heading"><h3 id="gl-title"><Scale size={18}/>{t("دفتر الأستاذ والتسويات", "General ledger & reconciliation")}</h3><span>{t("معاينة القيود واستيراد أرصدة الأستاذ", "Preview journals and import GL balances")}</span></div>
      <div className="operations-grid">
        {can("gl:write") && <form className="admin-card" onSubmit={e=>submit(e,async()=>{
          const result=await request<Journal>("/api/gl/journals/preview",{method:"POST",body:JSON.stringify({source_type:journalSourceType,source_id:journalSourceId,accounting_book_id:journalSourceType==="lifecycle_event"?journalBookId||null:undefined,idempotency_key:journalKey})});
          setJournal(result);
        })}>
          <h4>{t("معاينة قيد اليومية","Journal preview")}</h4>
          <label>{t("نوع المصدر","Source type")}<select value={journalSourceType} onChange={e=>setJournalSourceType(e.target.value)}><option value="depreciation_run">depreciation_run</option><option value="lifecycle_event">lifecycle_event</option></select></label>
          <label>{t("معرّف المصدر المرحّل","Posted source ID")}<input value={journalSourceId} onChange={e=>setJournalSourceId(e.target.value)} required placeholder="UUID"/></label>
          {journalSourceType==="lifecycle_event"&&<label>{t("معرّف دفتر الأصول","Accounting book ID")}<input value={journalBookId} onChange={e=>setJournalBookId(e.target.value)} required placeholder="UUID"/></label>}
          <label>{t("مفتاح منع التكرار","Idempotency key")}<input value={journalKey} onChange={e=>setJournalKey(e.target.value)} required maxLength={120}/></label>
          <button className="primary-button" disabled={busy}>{t("إنشاء المعاينة","Create preview")}</button>
        </form>}
        {can("reconciliation:write") && <form className="admin-card" onSubmit={e=>submit(e,async()=>{
          const parsed=JSON.parse(glLines);
          if(!Array.isArray(parsed))throw new Error(t("يجب أن تكون السطور مصفوفة JSON","Lines must be a JSON array"));
          const imported=await request<{id:string}>("/api/gl/balances/import",{method:"POST",body:JSON.stringify({legal_entity_id:entityId,accounting_period_id:glPeriodId,source_reference:glSource,idempotency_key:glKey,lines:parsed})});
          setGlImportId(imported.id);
        })}>
          <h4>{t("استيراد ميزان الأستاذ","Import GL balances")}</h4>
          <label>{t("الفترة المحاسبية","Accounting period")}<select value={glPeriodId} onChange={e=>setGlPeriodId(e.target.value)} required>{entityPeriods.map(p=><option key={p.id} value={p.id}>{p.code} · {p.status}</option>)}</select></label>
          <label>{t("مرجع المصدر","Source reference")}<input value={glSource} onChange={e=>setGlSource(e.target.value)} required/></label>
          <label>{t("مفتاح منع التكرار","Idempotency key")}<input value={glKey} onChange={e=>setGlKey(e.target.value)} required/></label>
          <label>{t("سطور الأرصدة بصيغة JSON","Balance lines (JSON)")}<textarea rows={5} value={glLines} onChange={e=>setGlLines(e.target.value)}/></label>
          <button className="primary-button" disabled={busy||!glPeriodId}>{t("استيراد الأرصدة","Import balances")}</button>
          {glImportId&&<p className="field-hint">{t("معرّف الاستيراد: ","Import ID: ")}<code>{glImportId}</code></p>}
        </form>}
      </div>
      {can("reconciliation:write") && <form className="admin-card reconciliation-form" onSubmit={e=>submit(e,async()=>{
        if(!glImportId)throw new Error(t("استورد ميزان الأستاذ أولاً","Import a GL balance first"));
        const result=await request<Reconciliation>("/api/gl/reconciliation",{method:"POST",body:JSON.stringify({accounting_book_id:journalBookId,accounting_period_id:glPeriodId,gl_import_id:glImportId})});
        setReconciliation(result);
      })}>
        <h4>{t("مطابقة دفتر الأصول مع الأستاذ العام","Reconcile subledger to general ledger")}</h4>
        <label>{t("معرّف دفتر الأصول","Accounting book ID")}<input value={journalBookId} onChange={e=>setJournalBookId(e.target.value)} required placeholder="UUID"/></label>
        <button className="primary-button" disabled={busy||!glImportId}>{t("تشغيل المطابقة","Run reconciliation")}</button>
      </form>}
      {journal&&<div className="data-card"><div className="section-heading"><h4>{t("القيد المحاسبي","Journal batch")} · {journal.batch.status}</h4>{journal.batch.total_debit} / {journal.batch.total_credit} {journal.batch.currency}</div><div className="asset-table-wrap"><table className="asset-table"><thead><tr><th>#</th><th>{t("الحساب","Account")}</th><th>{t("مدين","Debit")}</th><th>{t("دائن","Credit")}</th><th>{t("البيان","Description")}</th></tr></thead><tbody>{journal.lines.map(line=><tr key={line.id}><td>{line.line_number}</td><td>{line.account_id}</td><td>{line.debit}</td><td>{line.credit}</td><td>{line.description}</td></tr>)}</tbody></table></div>{journal.batch.status!=="exported"&&can("gl:write")&&<button className="primary-button" disabled={busy} onClick={()=>void action(async()=>{await request("/api/gl/journals/"+journal.batch.id+"/export",{method:"POST"});setJournal(current=>current?{...current,batch:{...current.batch,status:"exported"}}:current);})}>{t("تصدير القيد","Export journal")}</button>}</div>}
      {reconciliation&&<div className="data-card"><div className="section-heading"><h4>{t("نتيجة المطابقة","Reconciliation result")}</h4><strong>{reconciliation.run.total_difference}</strong></div><p>{t("متطابق: ","Matched: ")}{reconciliation.run.matched_count} · {t("غير متطابق: ","Unmatched: ")}{reconciliation.run.unmatched_count}</p><div className="asset-table-wrap"><table className="asset-table"><thead><tr><th>{t("الحساب","Account")}</th><th>{t("دفتر الأصول","Subledger")}</th><th>{t("الأستاذ العام","GL")}</th><th>{t("الفرق","Difference")}</th><th>{t("الحالة","Status")}</th></tr></thead><tbody>{reconciliation.lines.map(line=><tr key={line.id}><td>{line.account_id}</td><td>{line.subledger_balance}</td><td>{line.gl_balance}</td><td>{line.difference}</td><td>{line.status}</td></tr>)}</tbody></table></div></div>}
    </section>}
    {can("audit:read")&&<section className="control-panel" aria-labelledby="audit-title"><div className="control-panel-heading"><h3 id="audit-title"><FileSearch size={18}/>{t("سجل التدقيق","Audit trail")}</h3><div className="inline-actions"><input aria-label={t("تصفية نوع السجل","Filter object type")} placeholder={t("نوع الكائن","Object type")} value={auditObjectType} onChange={e=>setAuditObjectType(e.target.value)}/><button className="secondary-button" disabled={busy} onClick={()=>void action(refreshAudit)}><RefreshCw size={14}/>{t("تحميل السجل","Load audit")}</button></div></div><div className="asset-table-wrap"><table className="asset-table"><thead><tr><th>{t("التوقيت","Timestamp")}</th><th>{t("الحدث","Action")}</th><th>{t("نوع الكائن","Object")}</th><th>{t("المعرّف","Object ID")}</th><th>{t("الفاعل","Actor")}</th><th>{t("المرجع","Correlation")}</th></tr></thead><tbody>{auditRows.map(row=><tr key={row.id}><td>{new Date(row.occurred_at).toLocaleString(english?"en":"ar")}</td><td>{row.action}</td><td>{row.object_type}</td><td>{row.object_id}</td><td>{row.actor_id}</td><td>{row.correlation_reference??"—"}</td></tr>)}{!auditRows.length&&<tr><td colSpan={6}>{t("حمّل السجل لعرض الأحداث المتاحة.","Load the audit trail to view available events.")}</td></tr>}</tbody></table></div></section>}
  </section>;
}
