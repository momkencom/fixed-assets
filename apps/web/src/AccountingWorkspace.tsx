import { useEffect, useMemo, useState, type FormEvent } from "react";
import { Calculator, BookOpen, FileCheck2, RefreshCw } from "lucide-react";

type PeriodOption = { id: string; legal_entity_id: string; code: string; starts_on: string; ends_on: string; status: string };
type AssetOption = { id: string; asset_tag: string; name: string; acquisition_cost: string; residual_value: string; in_service_date: string; useful_life_months: number };
type Book = { id: string; legal_entity_id: string; code: string; name: string; book_type: string; currency: string; is_active: boolean };
type Policy = { id: string; accounting_book_id: string; version: number; method: string; convention: string; rounding_scale: number; effective_from: string };
type Preview = { run_id: string; status: string; asset_count: number; total_depreciation: string; currency: string; lines: { asset_id: string; policy_id: string; depreciation: string; calculation: Record<string, unknown> }[] };

type Props = {
  entityId: string;
  periods: PeriodOption[];
  assets: AssetOption[];
  permissions: string[];
  english: boolean;
};

const api = import.meta.env.VITE_API_URL ?? "";

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const response = await fetch(api + path, {
    credentials: "include",
    ...init,
    headers: {
      ...(init.body && !(init.body instanceof FormData) ? { "Content-Type": "application/json" } : {}),
      ...init.headers,
    },
  });
  const payload = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(payload.error ?? "Request failed");
  return payload as T;
}

function key() {
  return globalThis.crypto?.randomUUID?.() ?? "dep-" + Date.now().toString(36) + "-" + Math.random().toString(36).slice(2);
}

export default function AccountingWorkspace({ entityId, periods, assets, permissions, english }: Props) {
  const canRead = permissions.includes("accounting:read");
  const canWrite = permissions.includes("accounting:write");
  const t = (ar: string, en: string) => english ? en : ar;
  const [books, setBooks] = useState<Book[]>([]);
  const [policies, setPolicies] = useState<Policy[]>([]);
  const [selectedBookId, setSelectedBookId] = useState("");
  const [selectedPeriodId, setSelectedPeriodId] = useState("");
  const [selectedAssetId, setSelectedAssetId] = useState("");
  const [bookCode, setBookCode] = useState("");
  const [bookName, setBookName] = useState("");
  const [bookType, setBookType] = useState("financial");
  const [bookCurrency, setBookCurrency] = useState("YER");
  const [policyVersion, setPolicyVersion] = useState("1");
  const [convention, setConvention] = useState("full_month");
  const [roundingScale, setRoundingScale] = useState("2");
  const [effectiveFrom, setEffectiveFrom] = useState("");
  const [policyId, setPolicyId] = useState("");
  const [bookCost, setBookCost] = useState("");
  const [residualValue, setResidualValue] = useState("0");
  const [usefulLife, setUsefulLife] = useState("60");
  const [inServiceDate, setInServiceDate] = useState("");
  const [idempotencyKey, setIdempotencyKey] = useState<string>(key);
  const [preview, setPreview] = useState<Preview | null>(null);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);

  const entityPeriods = useMemo(() => periods.filter(p => p.legal_entity_id === entityId), [periods, entityId]);
  const openPeriods = entityPeriods.filter(p => p.status === "open");
  const entityBooks = books.filter(b => b.legal_entity_id === entityId);
  const selectedBook = entityBooks.find(b => b.id === selectedBookId);
  const selectedAsset = assets.find(a => a.id === selectedAssetId);

  async function loadBooks() {
    if (!canRead || !entityId) { setBooks([]); return; }
    const rows = await request<Book[]>("/api/accounting/books");
    setBooks(rows);
    const current = rows.filter(b => b.legal_entity_id === entityId);
    if (!current.some(b => b.id === selectedBookId)) setSelectedBookId(current[0]?.id ?? "");
  }

  async function loadPolicies(bookId: string) {
    if (!bookId || !canRead) { setPolicies([]); return; }
    const rows = await request<Policy[]>("/api/accounting/books/" + bookId + "/policies");
    setPolicies(rows);
    setPolicyId(rows[0]?.id ?? "");
    setPolicyVersion(String(rows.reduce((max, p) => Math.max(max, p.version), 0) + 1));
  }

  useEffect(() => {
    loadBooks().catch(e => setError(e instanceof Error ? e.message : "Unable to load books"));
  }, [entityId, canRead]);

  useEffect(() => {
    if (selectedBookId) loadPolicies(selectedBookId).catch(e => setError(e instanceof Error ? e.message : "Unable to load policies"));
    else setPolicies([]);
  }, [selectedBookId, canRead]);

  useEffect(() => {
    if (!entityPeriods.some(p => p.id === selectedPeriodId)) setSelectedPeriodId(openPeriods[0]?.id ?? "");
  }, [entityId, periods]);

  useEffect(() => {
    if (!assets.some(a => a.id === selectedAssetId)) setSelectedAssetId(assets[0]?.id ?? "");
  }, [assets]);

  useEffect(() => {
    if (selectedAsset) {
      setBookCost(selectedAsset.acquisition_cost);
      setResidualValue(selectedAsset.residual_value);
      setUsefulLife(String(selectedAsset.useful_life_months));
      setInServiceDate(selectedAsset.in_service_date);
    }
  }, [selectedAssetId, assets]);

  async function action(fn: () => Promise<void>) {
    setBusy(true); setError(""); setNotice("");
    try { await fn(); setNotice(t("اكتملت العملية بنجاح", "Operation completed")); }
    catch (e) { setError(e instanceof Error ? e.message : t("تعذر تنفيذ العملية", "The operation failed")); }
    finally { setBusy(false); }
  }

  async function submit(event: FormEvent<HTMLFormElement>, fn: () => Promise<void>) {
    event.preventDefault();
    await action(fn);
  }

  if (!canRead && !canWrite) return null;

  return (
    <section className="operations-workspace" id="accounting">
      <div className="section-heading">
        <div><span className="eyebrow">{t("المحاسبة والإهلاك", "ACCOUNTING & DEPRECIATION")}</span><h2><Calculator size={20} />{t("دفاتر الأصول وتشغيل الإهلاك", "Asset books & depreciation runs")}</h2></div>
        <button className="secondary-button" type="button" onClick={() => void action(loadBooks)} disabled={busy}><RefreshCw size={15} />{t("تحديث", "Refresh")}</button>
      </div>
      {error && <div className="error workspace-message" role="alert">{error}</div>}
      {notice && <div className="success workspace-message" role="status">{notice}</div>}
      <div className="operations-grid">
        {canWrite && (
          <form className="admin-card" onSubmit={e => submit(e, async () => {
            await request<Book>("/api/accounting/books", { method: "POST", body: JSON.stringify({ legal_entity_id: entityId, code: bookCode, name: bookName, book_type: bookType, currency: bookCurrency }) });
            setBookCode(""); setBookName(""); await loadBooks();
          })}>
            <h3><BookOpen size={17} />{t("إنشاء دفتر أصول", "Create accounting book")}</h3>
            <label>{t("رمز الدفتر", "Book code")}<input value={bookCode} onChange={e => setBookCode(e.target.value)} required maxLength={30} /></label>
            <label>{t("اسم الدفتر", "Book name")}<input value={bookName} onChange={e => setBookName(e.target.value)} required maxLength={160} /></label>
            <label>{t("نوع الدفتر", "Book type")}<select value={bookType} onChange={e => setBookType(e.target.value)}><option value="financial">financial</option><option value="management">management</option><option value="tax">tax</option></select></label>
            <label>{t("العملة", "Currency")}<input value={bookCurrency} onChange={e => setBookCurrency(e.target.value.toUpperCase())} required minLength={3} maxLength={3} /></label>
            <button className="primary-button" disabled={busy || !entityId}>{t("حفظ الدفتر", "Save book")}</button>
          </form>
        )}
        <div className="data-card">
          <h3>{t("دفاتر الكيان", "Entity books")}</h3>
          {entityBooks.length ? entityBooks.map(book => <button type="button" className={"book-choice" + (book.id === selectedBookId ? " selected" : "")} key={book.id} onClick={() => setSelectedBookId(book.id)}><b>{book.code} · {book.name}</b><span>{book.book_type} · {book.currency}</span></button>) : <p>{t("لا توجد دفاتر لهذا الكيان بعد.", "No books exist for this entity yet.")}</p>}
        </div>
      </div>

      {selectedBook && (
        <>
          <div className="operations-grid">
            {canWrite && (
              <form className="admin-card" onSubmit={e => submit(e, async () => {
                const policy = await request<Policy>("/api/accounting/books/" + selectedBook.id + "/policies", { method: "POST", body: JSON.stringify({ version: Number(policyVersion), convention, rounding_scale: Number(roundingScale), effective_from: effectiveFrom }) });
                setPolicies(current => [policy, ...current]); setPolicyId(policy.id); setPolicyVersion(String(policy.version + 1));
              })}>
                <h3>{t("سياسة إهلاك بإصدار جديد", "New depreciation policy version")}</h3>
                <label>{t("رقم الإصدار", "Version")}<input type="number" min="1" value={policyVersion} onChange={e => setPolicyVersion(e.target.value)} required /></label>
                <label>{t("تاريخ السريان", "Effective from")}<input type="date" value={effectiveFrom} onChange={e => setEffectiveFrom(e.target.value)} required /></label>
                <label>{t("اتفاقية بدء الإهلاك", "Depreciation convention")}<select value={convention} onChange={e => setConvention(e.target.value)}><option value="full_month">full_month</option><option value="next_month">next_month</option><option value="daily_prorata">daily_prorata</option></select></label>
                <label>{t("منازل التقريب", "Rounding scale")}<select value={roundingScale} onChange={e => setRoundingScale(e.target.value)}>{[0,1,2,3,4].map(n => <option key={n} value={n}>{n}</option>)}</select></label>
                <button className="primary-button" disabled={busy || !canWrite}>{t("حفظ السياسة", "Save policy")}</button>
              </form>
            )}
            <div className="data-card">
              <h3>{t("سياسات الدفتر", "Book policies")}</h3>
              {policies.length ? policies.map(policy => <button type="button" className={"book-choice" + (policy.id === policyId ? " selected" : "")} key={policy.id} onClick={() => setPolicyId(policy.id)}><b>{t("إصدار ", "Version ")}{policy.version} · {policy.convention}</b><span>{policy.effective_from} · {t("تقريب ", "Scale ")}{policy.rounding_scale}</span></button>) : <p>{t("أنشئ أول سياسة لهذا الدفتر.", "Create the first policy for this book.")}</p>}
            </div>
          </div>

          {canWrite && (
            <form className="asset-form" onSubmit={e => submit(e, async () => {
              if (!selectedAsset) throw new Error(t("لا توجد أصول متاحة للكيان.", "No assets are available for this entity."));
              await request("/api/accounting/books/" + selectedBook.id + "/assets", { method: "POST", body: JSON.stringify({ asset_id: selectedAsset.id, policy_id: policyId, acquisition_cost: bookCost || selectedAsset.acquisition_cost, residual_value: residualValue, useful_life_months: Number(usefulLife), in_service_date: inServiceDate }) });
            })}>
              <h3>{t("ربط أصل بالدفتر", "Assign asset to book")}</h3>
              <div className="asset-fields">
                <label>{t("الأصل", "Asset")}<select value={selectedAssetId} onChange={e => { const asset = assets.find(a => a.id === e.target.value); setSelectedAssetId(e.target.value); setBookCost(asset?.acquisition_cost ?? ""); setUsefulLife(String(asset?.useful_life_months ?? 60)); }} required>{assets.map(asset => <option key={asset.id} value={asset.id}>{asset.asset_tag} · {asset.name}</option>)}</select></label>
                <label>{t("سياسة الإهلاك", "Depreciation policy")}<select value={policyId} onChange={e => setPolicyId(e.target.value)} required>{policies.map(policy => <option key={policy.id} value={policy.id}>v{policy.version} · {policy.convention}</option>)}</select></label>
                <label>{t("التكلفة في هذا الدفتر", "Book acquisition cost")}<input inputMode="decimal" value={bookCost} onChange={e => setBookCost(e.target.value)} required /></label>
                <label>{t("القيمة المتبقية", "Residual value")}<input inputMode="decimal" value={residualValue} onChange={e => setResidualValue(e.target.value)} required /></label>
                <label>{t("العمر الإنتاجي بالأشهر", "Useful life in months")}<input type="number" min="1" value={usefulLife} onChange={e => setUsefulLife(e.target.value)} required /></label>
                <label>{t("تاريخ بدء الاستخدام", "In-service date")}<input type="date" value={inServiceDate} onChange={e => setInServiceDate(e.target.value)} required /></label>
              </div>
              <button className="primary-button" disabled={busy || !assets.length || !policies.length}>{t("اعتماد ربط الأصل", "Assign asset to book")}</button>
              <p className="field-hint">{t("تُحفظ التكلفة والقيمة المتبقية والعمر الإنتاجي بصورة مستقلة لكل دفتر.", "Cost, residual value and useful life are stored independently for each book.")}</p>
            </form>
          )}

          <form className="admin-card run-preview-form" onSubmit={e => submit(e, async () => {
            const result = await request<Preview>("/api/depreciation/runs/preview", { method: "POST", body: JSON.stringify({ accounting_book_id: selectedBook.id, accounting_period_id: selectedPeriodId, idempotency_key: idempotencyKey }) });
            setPreview(result);
          })}>
            <h3><Calculator size={17} />{t("معاينة تشغيل الإهلاك", "Preview depreciation run")}</h3>
            <label>{t("الفترة المحاسبية", "Accounting period")}<select value={selectedPeriodId} onChange={e => setSelectedPeriodId(e.target.value)} required>{openPeriods.map(period => <option key={period.id} value={period.id}>{period.code} · {period.starts_on} — {period.ends_on}</option>)}</select></label>
            <label>{t("مفتاح منع التكرار", "Idempotency key")}<input value={idempotencyKey} onChange={e => setIdempotencyKey(e.target.value)} required maxLength={120} /></label>
            <div className="inline-actions"><button className="primary-button" disabled={busy || !canWrite || !selectedPeriodId}>{t("احتساب المعاينة", "Calculate preview")}</button><button className="secondary-button" type="button" onClick={() => { setIdempotencyKey(key()); setPreview(null); }}>{t("مفتاح جديد", "New key")}</button></div>
          </form>

          {preview && (
            <div className="data-card depreciation-result">
              <div className="section-heading"><div><h3><FileCheck2 size={17} />{t("نتيجة المعاينة", "Preview result")}</h3><p>{t("الحالة: ", "Status: ")}{preview.status} · {t("الأصول: ", "Assets: ")}{preview.asset_count}</p></div><strong>{preview.total_depreciation} {preview.currency}</strong></div>
              <p className="field-hint">{t("معرّف التشغيل: ", "Run ID: ")}{preview.run_id}</p>
              <div className="asset-table-wrap"><table className="asset-table"><thead><tr><th>{t("معرّف الأصل", "Asset ID")}</th><th>{t("الإهلاك للفترة", "Period depreciation")}</th><th>{t("تفاصيل الحساب", "Calculation evidence")}</th></tr></thead><tbody>{preview.lines.map(line => <tr key={line.asset_id}><td>{assets.find(a => a.id === line.asset_id)?.asset_tag ?? line.asset_id}</td><td>{line.depreciation} {preview.currency}</td><td><details><summary>{t("عرض اللقطة", "View snapshot")}</summary><pre>{JSON.stringify(line.calculation, null, 2)}</pre></details></td></tr>)}{!preview.lines.length && <tr><td colSpan={3}>{t("لا توجد مبالغ إهلاك لهذه الفترة.", "No depreciation amounts for this period.")}</td></tr>}</tbody></table></div>
              {canWrite && preview.status !== "posted" && <button className="primary-button" disabled={busy} onClick={() => void action(async () => {
                await request("/api/depreciation/runs/" + preview.run_id + "/post", { method: "POST", body: JSON.stringify({ idempotency_key: idempotencyKey }) });
                setPreview(current => current ? { ...current, status: "posted" } : current);
              })}>{t("ترحيل التشغيل", "Post depreciation run")}</button>}
              {preview.status === "posted" && <p className="success">{t("تم ترحيل التشغيل. اللقطة المحاسبية غير قابلة للتعديل.", "Run posted. The accounting snapshot is immutable.")}</p>}
            </div>
          )}
        </>
      )}
    </section>
  );
}
