import { useEffect, useMemo, useState, type FormEvent } from "react";
import { ArrowLeftRight, ClipboardList, History, RotateCcw } from "lucide-react";

type PeriodOption = { id: string; legal_entity_id: string; code: string; starts_on: string; ends_on: string; status: string };
type BranchOption = { id: string; legal_entity_id: string; code: string; name: string };
type AssetOption = { id: string; asset_tag: string; name: string };
type EventType = "capitalization" | "cost_adjustment" | "transfer" | "retirement" | "disposal" | "reversal";
type LifecycleEvent = {
  id: string; asset_id: string; event_type: EventType; effective_date: string; status: string;
  reason: string; source_reference: string | null; created_by: string; created_at: string;
  posted_by: string | null; posted_at: string | null; before_snapshot: unknown; after_snapshot: unknown;
};

type Props = {
  entityId: string;
  periods: PeriodOption[];
  branches: BranchOption[];
  assets: AssetOption[];
  permissions: string[];
  currentUserId: string;
  english: boolean;
};

const api = import.meta.env.VITE_API_URL ?? "";
async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const response = await fetch(api + path, {
    credentials: "include",
    ...init,
    headers: { ...(init.body ? { "Content-Type": "application/json" } : {}), ...init.headers },
  });
  const payload = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(payload.error ?? "Request failed");
  return payload as T;
}
const makeKey = () => globalThis.crypto?.randomUUID?.() ?? "life-" + Date.now().toString(36) + "-" + Math.random().toString(36).slice(2);

export default function LifecycleWorkspace({ entityId, periods, branches, assets, permissions, currentUserId, english }: Props) {
  const canRead = permissions.includes("lifecycle:read");
  const canWrite = permissions.includes("lifecycle:write");
  const canApprove = permissions.includes("lifecycle:approve");
  const t = (ar: string, en: string) => english ? en : ar;
  const [assetId, setAssetId] = useState("");
  const [events, setEvents] = useState<LifecycleEvent[]>([]);
  const [eventType, setEventType] = useState<EventType>("capitalization");
  const [periodId, setPeriodId] = useState("");
  const [effectiveDate, setEffectiveDate] = useState("");
  const [reason, setReason] = useState("");
  const [sourceReference, setSourceReference] = useState("");
  const [amount, setAmount] = useState("");
  const [proceeds, setProceeds] = useState("");
  const [disposalPercent, setDisposalPercent] = useState("100");
  const [destinationBranchId, setDestinationBranchId] = useState("");
  const [reversalOf, setReversalOf] = useState("");
  const [idempotencyKey, setIdempotencyKey] = useState<string>(makeKey);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");

  const openPeriods = useMemo(() => periods.filter(p => p.legal_entity_id === entityId && p.status === "open"), [periods, entityId]);
  const entityBranches = useMemo(() => branches.filter(b => b.legal_entity_id === entityId), [branches, entityId]);
  const postedEvents = events.filter(e => e.status === "posted");

  async function loadEvents(id: string) {
    if (!id || !canRead) { setEvents([]); return; }
    setEvents(await request<LifecycleEvent[]>("/api/assets/" + id + "/lifecycle-events"));
  }

  useEffect(() => {
    if (!assets.some(a => a.id === assetId)) setAssetId(assets[0]?.id ?? "");
  }, [assets]);
  useEffect(() => {
    if (assetId) loadEvents(assetId).catch(e => setError(e instanceof Error ? e.message : "Unable to load lifecycle events"));
    else setEvents([]);
  }, [assetId, canRead]);
  useEffect(() => {
    if (!openPeriods.some(p => p.id === periodId)) setPeriodId(openPeriods[0]?.id ?? "");
  }, [entityId, periods]);

  async function action(fn: () => Promise<void>) {
    setBusy(true); setError(""); setNotice("");
    try { await fn(); setNotice(t("اكتملت العملية بنجاح", "Operation completed")); }
    catch (e) { setError(e instanceof Error ? e.message : t("تعذر تنفيذ العملية", "The operation failed")); }
    finally { setBusy(false); }
  }
  async function submit(e: FormEvent<HTMLFormElement>) { e.preventDefault(); await action(async () => {
    if (!assetId) throw new Error(t("اختر أصلاً أولاً", "Select an asset first"));
    const payload: Record<string, unknown> = {
      event_type: eventType, accounting_period_id: periodId, effective_date: effectiveDate,
      idempotency_key: idempotencyKey, reason, source_reference: sourceReference || null,
    };
    if (eventType === "capitalization" || eventType === "cost_adjustment") payload.amount = amount;
    if (eventType === "disposal") { payload.proceeds = proceeds; payload.disposal_percent = disposalPercent; }
    if (eventType === "transfer") payload.destination_branch_id = destinationBranchId;
    if (eventType === "reversal") payload.reversal_of = reversalOf;
    await request<LifecycleEvent>("/api/assets/" + assetId + "/lifecycle-events", { method: "POST", body: JSON.stringify(payload) });
    setReason(""); setSourceReference(""); setAmount(""); setProceeds(""); setDisposalPercent("100");
    setIdempotencyKey(makeKey()); await loadEvents(assetId);
  }); }

  if (!canRead && !canWrite && !canApprove) return null;

  return (
    <section className="operations-workspace lifecycle-workspace" id="lifecycle">
      <div className="section-heading"><div><span className="eyebrow">{t("دورة حياة الأصل", "ASSET LIFECYCLE")}</span><h2><History size={20} />{t("المعاملات والموافقات", "Transactions & approvals")}</h2></div></div>
      {error && <div className="error workspace-message" role="alert">{error}</div>}
      {notice && <div className="success workspace-message" role="status">{notice}</div>}
      <div className="data-card lifecycle-selector">
        <label>{t("الأصل", "Asset")}<select value={assetId} onChange={e => setAssetId(e.target.value)}>{assets.map(a => <option key={a.id} value={a.id}>{a.asset_tag} · {a.name}</option>)}</select></label>
      </div>
      {canWrite && (
        <form className="asset-form" onSubmit={submit}>
          <h3><ClipboardList size={17} />{t("إنشاء معاملة مسودة", "Create lifecycle draft")}</h3>
          <div className="asset-fields">
            <label>{t("نوع المعاملة", "Event type")}<select value={eventType} onChange={e => setEventType(e.target.value as EventType)}>
              <option value="capitalization">capitalization</option><option value="cost_adjustment">cost_adjustment</option><option value="transfer">transfer</option><option value="retirement">retirement</option><option value="disposal">disposal</option><option value="reversal">reversal</option>
            </select></label>
            <label>{t("الفترة المحاسبية", "Accounting period")}<select value={periodId} onChange={e => setPeriodId(e.target.value)} required>{openPeriods.map(p => <option key={p.id} value={p.id}>{p.code} · {p.starts_on} — {p.ends_on}</option>)}</select></label>
            <label>{t("تاريخ السريان", "Effective date")}<input type="date" value={effectiveDate} onChange={e => setEffectiveDate(e.target.value)} required /></label>
            {(eventType === "capitalization" || eventType === "cost_adjustment") && <label>{t("مبلغ التكلفة", "Cost amount")}<input inputMode="decimal" value={amount} onChange={e => setAmount(e.target.value)} required /></label>}
            {eventType === "disposal" && <>
              <label>{t("نسبة الاستبعاد %", "Disposal percent")}<input type="number" min="0.0001" max="100" step="0.0001" value={disposalPercent} onChange={e => setDisposalPercent(e.target.value)} required /></label>
              <label>{t("متحصلات البيع", "Disposal proceeds")}<input inputMode="decimal" value={proceeds} onChange={e => setProceeds(e.target.value)} required /></label>
            </>}
            {eventType === "transfer" && <label>{t("الفرع المستلم", "Destination branch")}<select value={destinationBranchId} onChange={e => setDestinationBranchId(e.target.value)} required><option value="">{t("اختر الفرع", "Select branch")}</option>{entityBranches.map(b => <option key={b.id} value={b.id}>{b.code} · {b.name}</option>)}</select></label>}
            {eventType === "reversal" && <label>{t("المعاملة الأصلية", "Original posted event")}<select value={reversalOf} onChange={e => setReversalOf(e.target.value)} required><option value="">{t("اختر المعاملة", "Select event")}</option>{postedEvents.map(e => <option key={e.id} value={e.id}>{e.event_type} · {e.effective_date} · {e.id.slice(0, 8)}</option>)}</select></label>}
            <label>{t("مرجع المصدر", "Source reference")}<input value={sourceReference} onChange={e => setSourceReference(e.target.value)} maxLength={160} /></label>
            <label>{t("مفتاح منع التكرار", "Idempotency key")}<input value={idempotencyKey} onChange={e => setIdempotencyKey(e.target.value)} required maxLength={120} /></label>
          </div>
          <label>{t("سبب المعاملة", "Reason")}<textarea value={reason} onChange={e => setReason(e.target.value)} required maxLength={1000} rows={2} /></label>
          <div className="inline-actions"><button className="primary-button" disabled={busy || !assetId || !periodId}>{t("حفظ كمسودة", "Save draft")}</button><button type="button" className="secondary-button" onClick={() => setIdempotencyKey(makeKey())}>{t("مفتاح جديد", "New key")}</button></div>
        </form>
      )}
      <div className="data-card">
        <h3><ArrowLeftRight size={17} />{t("سجل المعاملات", "Lifecycle timeline")}</h3>
        {!events.length ? <p>{t("لا توجد معاملات مسجلة لهذا الأصل.", "No lifecycle events recorded for this asset.")}</p> : <div className="lifecycle-list">{events.map(event => <article className="lifecycle-event" key={event.id}>
          <div className="lifecycle-event-heading"><b>{event.event_type}</b><span className={event.status === "posted" ? "status-open" : "status-pending"}>{event.status}</span></div>
          <p>{event.effective_date} · {event.reason}</p>
          {event.source_reference && <small>{t("مرجع: ", "Reference: ")}{event.source_reference}</small>}
          <details><summary>{t("عرض أثر الأصل", "View asset snapshots")}</summary><div className="snapshot-grid"><pre>{JSON.stringify(event.before_snapshot, null, 2)}</pre><pre>{JSON.stringify(event.after_snapshot, null, 2)}</pre></div></details>
          <div className="inline-actions">
            {canApprove && event.status !== "posted" && event.created_by !== currentUserId && <button type="button" className="primary-button" disabled={busy} onClick={() => void action(async () => {
              await request("/api/lifecycle-events/" + event.id + "/post", { method: "POST" });
              await loadEvents(assetId);
            })}>{t("موافقة وترحيل", "Approve & post")}</button>}
            {event.status !== "posted" && event.created_by === currentUserId && <small>{t("بانتظار موافقة مستخدم آخر.", "Awaiting approval by another user.")}</small>}
            {event.posted_by && <small>{t("رحّل بواسطة: ", "Posted by: ")}{event.posted_by.slice(0, 8)}</small>}
          </div>
        </article>)}</div>}
      </div>
      <p className="field-hint"><RotateCcw size={14} /> {t("لا يتم تعديل المعاملات المرحلة؛ التصحيح يتم بإنشاء معاملة عكسية مستقلة.", "Posted events are immutable; corrections use a separate reversal event.")}</p>
    </section>
  );
}
