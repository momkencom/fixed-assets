import { useEffect, useState, type FormEvent } from "react";
import { Building2, CalendarDays, Languages, LockKeyhole, LogOut, ShieldCheck, Users, Search, Upload, Package } from "lucide-react";
import AccountingWorkspace from "./AccountingWorkspace";
import LifecycleWorkspace from "./LifecycleWorkspace";
import ControlWorkspace from "./ControlWorkspace";

type User = { id: string; username: string; permissions: string[] };
type Entity = { id: string; code: string; name: string; functional_currency: string };
type Branch = { id: string; legal_entity_id: string; code: string; name: string };
type Period = { id: string; legal_entity_id: string; code: string; starts_on: string; ends_on: string; status: string };
type AssetCategory = { id: string; legal_entity_id: string; code: string; name: string; default_useful_life_months: number };
type Asset = { id: string; asset_tag: string; name: string; category_code: string; serial_number: string | null; acquisition_cost: string; residual_value: string; in_service_date: string; status: string; useful_life_months: number };
type ImportPreview = { batch_id: string; total_rows: number; accepted_rows: number; rejected_rows: number; rows: { row_number: number; status: string; errors: string[]; asset_tag: string | null; name: string | null }[] };
const api = import.meta.env.VITE_API_URL ?? "";

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const response = await fetch(`${api}${path}`, {
    credentials: "include",
    ...init,
    headers: { ...(init.body && !(init.body instanceof FormData) ? { "Content-Type": "application/json" } : {}), ...init.headers },
  });
  const payload = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(payload.error ?? "Request failed");
  return payload as T;
}

export default function App() {
  const [user, setUser] = useState<User | null>(null);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const [english, setEnglish] = useState(false);
  const [activeSection, setActiveSection] = useState(window.location.hash || "#overview");
  const [entities, setEntities] = useState<Entity[]>([]);
  const [branches, setBranches] = useState<Branch[]>([]);
  const [periods, setPeriods] = useState<Period[]>([]);
  const [assetCategories, setAssetCategories] = useState<AssetCategory[]>([]);
  const [assetRows, setAssetRows] = useState<Asset[]>([]);
  const [assetSearch, setAssetSearch] = useState("");
  const [assetPage, setAssetPage] = useState(1);
  const [assetTotal, setAssetTotal] = useState(0);
  const [assetBranchFilter, setAssetBranchFilter] = useState("");
  const [assetCategoryFilter, setAssetCategoryFilter] = useState("");
  const [assetStatusFilter, setAssetStatusFilter] = useState("");
  const [assetTag, setAssetTag] = useState("");
  const [assetName, setAssetName] = useState("");
  const [assetCategoryId, setAssetCategoryId] = useState("");
  const [assetBranchId, setAssetBranchId] = useState("");
  const [assetAcquisitionDate, setAssetAcquisitionDate] = useState("");
  const [assetServiceDate, setAssetServiceDate] = useState("");
  const [assetCost, setAssetCost] = useState("");
  const [assetResidual, setAssetResidual] = useState("0");
  const [assetLife, setAssetLife] = useState("60");
  const [categoryCode, setCategoryCode] = useState("");
  const [categoryName, setCategoryName] = useState("");
  const [categoryLife, setCategoryLife] = useState("60");
  const [importFile, setImportFile] = useState<File | null>(null);
  const [importPreview, setImportPreview] = useState<ImportPreview | null>(null);
  const [importSummary, setImportSummary] = useState<{ created_count: number; skipped_count: number; rejected_count: number } | null>(null);
  const [selectedEntity, setSelectedEntity] = useState("");
  const [entityCode, setEntityCode] = useState("");
  const [entityName, setEntityName] = useState("");
  const [currency, setCurrency] = useState("YER");
  const [branchCode, setBranchCode] = useState("");
  const [branchName, setBranchName] = useState("");
  const [periodCode, setPeriodCode] = useState("");
  const [periodStart, setPeriodStart] = useState("");
  const [periodEnd, setPeriodEnd] = useState("");
  const [newUsername, setNewUsername] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [newRole, setNewRole] = useState("asset_accountant");

  const t = (ar: string, en: string) => english ? en : ar;

  async function refreshWorkspace() {
    const [entityRows, branchRows, periodRows] = await Promise.all([
      request<Entity[]>("/api/admin/legal-entities"),
      request<Branch[]>("/api/admin/branches"),
      request<Period[]>("/api/admin/accounting-periods"),
    ]);
    setEntities(entityRows);
    setBranches(branchRows);
    setPeriods(periodRows);
    if (!selectedEntity && entityRows.length) setSelectedEntity(entityRows[0].id);
    if (user?.permissions.includes("assets:read")) {
      const entityId = selectedEntity || entityRows[0]?.id || "";
      const [cats, page] = await Promise.all([
        request<AssetCategory[]>("/api/asset-categories?legal_entity_id=" + entityId),
        request<{ items: Asset[]; total: number }>("/api/assets?legal_entity_id=" + entityId + "&page=" + assetPage + "&page_size=25&branch_id=" + assetBranchFilter + "&category_id=" + assetCategoryFilter + "&status=" + assetStatusFilter + "&search=" + encodeURIComponent(assetSearch)),
      ]);
      setAssetCategories(cats); setAssetRows(page.items); setAssetTotal(page.total);
      if (!assetCategoryId && cats.length) setAssetCategoryId(cats[0].id);
      if (!assetBranchId && branchRows.length) setAssetBranchId(branchRows[0].id);
    }
  }

  useEffect(() => {
    const syncActiveSection = () => setActiveSection(window.location.hash || "#overview");
    window.addEventListener("hashchange", syncActiveSection);
    return () => window.removeEventListener("hashchange", syncActiveSection);
  }, []);

  useEffect(() => {
    request<User>("/api/auth/me").then(setUser).catch(() => setUser(null));
  }, []);

  useEffect(() => {
    if (user) refreshWorkspace().catch((cause) => setError(cause instanceof Error ? cause.message : "Unable to load workspace"));
  }, [user, selectedEntity]);

  async function signIn(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setBusy(true);
    setError("");
    try {
      await request("/api/auth/login", { method: "POST", body: JSON.stringify({ username, password }) });
      setUser(await request<User>("/api/auth/me"));
      setPassword("");
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : t("حدث خطأ غير متوقع", "Unexpected error"));
    } finally {
      setBusy(false);
    }
  }

  async function signOut() {
    await request("/api/auth/logout", { method: "POST" });
    setUser(null);
    setEntities([]);
    setBranches([]);
    setPeriods([]);
    setAssetRows([]);
    setAssetCategories([]);
    setImportPreview(null);
  }

  async function runAction(action: () => Promise<void>) {
    setError("");
    setNotice("");
    try {
      await action();
      await refreshWorkspace();
      setNotice(t("تم الحفظ بنجاح", "Saved successfully"));
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : t("تعذر تنفيذ العملية", "The operation failed"));
    }
  }

  async function submitAction(event: FormEvent<HTMLFormElement>, action: () => Promise<void>) {
    event.preventDefault();
    await runAction(action);
  }

  const can = (permission: string) => Boolean(user?.permissions.includes(permission));

  return (
    <main className="app-shell" dir={english ? "ltr" : "rtl"}>
      <header className="topbar">
        <a className="brand" href="/" aria-label="Momken Fixed Assets home">
          <span className="brand-mark">M</span><span>Momken <b>Fixed Assets</b></span>
        </a>
        {user && entities.length > 0 && (
          <label className="entity-context">
            <span>{t("الكيان النشط", "Active entity")}</span>
            <select aria-label={t("اختيار الكيان النشط", "Select active entity")} value={selectedEntity} onChange={event => setSelectedEntity(event.target.value)}>
              {entities.map(entity => <option key={entity.id} value={entity.id}>{entity.code} — {entity.name}</option>)}
            </select>
          </label>
        )}
        <button className="language-button" onClick={() => setEnglish(!english)} aria-label={t("تغيير اللغة إلى الإنجليزية", "Switch language to Arabic")}>
          <Languages size={17} />{english ? "العربية" : "English"}
        </button>
      </header>

      {!user ? (
        <section className="login-layout">
          <div className="intro">
            <span className="eyebrow">{t("منظومة مالية مؤسسية", "ENTERPRISE ASSET CONTROL")}</span>
            <h1>{t("إدارة أصولك، بثقة ووضوح.", "Manage assets with clarity and control.")}</h1>
            <p>{t("منصة موحدة لإدارة دورة حياة الأصول الثابتة، والرقابة المحاسبية، وتتبع العهد والفروع.", "A unified workspace for fixed-asset lifecycle, accounting controls, custody and branches.")}</p>
            <div className="feature-list">
              <div><ShieldCheck /><span>{t("صلاحيات مؤسسية وسجل تدقيق", "Enterprise access and audit controls")}</span></div>
              <div><Building2 /><span>{t("الكيانات القانونية والفروع", "Legal entities and branches")}</span></div>
              <div><CalendarDays /><span>{t("الفترات المحاسبية", "Accounting periods")}</span></div>
            </div>
          </div>
          <form className="login-card" onSubmit={signIn}>
            <div className="card-icon"><LockKeyhole /></div>
            <h2>{t("تسجيل الدخول", "Sign in")}</h2>
            <p>{t("أدخل بيانات حسابك للمتابعة", "Enter your account credentials to continue")}</p>
            <label htmlFor="username">{t("اسم المستخدم", "Username")}</label>
            <input id="username" autoComplete="username" value={username} onChange={e => setUsername(e.target.value)} required minLength={3} />
            <label htmlFor="password">{t("كلمة المرور", "Password")}</label>
            <input id="password" type="password" autoComplete="current-password" value={password} onChange={e => setPassword(e.target.value)} required />
            {error && <div className="error" role="alert">{error}</div>}
            <button className="primary-button" disabled={busy}>{busy ? t("جارٍ الدخول…", "Signing in…") : t("دخول آمن", "Secure sign in")}</button>
            <small>{t("اتصل بمسؤول النظام للحصول على بيانات الدخول.", "Contact your system administrator for access.")}</small>
          </form>
        </section>
      ) : (
        <section className="dashboard">
          <aside className="workspace-sidebar" aria-label={t("التنقل الرئيسي","Main navigation")}>
            <div className="sidebar-caption">{t("مساحة العمل","WORKSPACE")}</div>
            <a href="#overview" className={`nav-link${activeSection === "#overview" ? " active" : ""}`} aria-current={activeSection === "#overview" ? "page" : undefined}><Building2 size={17}/>{t("نظرة عامة","Overview")}</a>
            {can("assets:read") && <a href="#assets" className={`nav-link${activeSection === "#assets" ? " active" : ""}`} aria-current={activeSection === "#assets" ? "page" : undefined}><Package size={17}/>{t("سجل الأصول","Asset register")}</a>}
            {can("accounting:read") && <a href="#accounting" className={`nav-link${activeSection === "#accounting" ? " active" : ""}`} aria-current={activeSection === "#accounting" ? "page" : undefined}><CalendarDays size={17}/>{t("المحاسبة والإهلاك","Accounting & depreciation")}</a>}
            {can("lifecycle:read") && <a href="#lifecycle" className={`nav-link${activeSection === "#lifecycle" ? " active" : ""}`} aria-current={activeSection === "#lifecycle" ? "page" : undefined}><ShieldCheck size={17}/>{t("دورة حياة الأصل","Asset lifecycle")}</a>}
            {(can("inventory:read") || can("inventory:write") || can("gl:read") || can("gl:write") || can("reconciliation:write") || can("audit:read")) && <a href="#controls" className={`nav-link${activeSection === "#controls" ? " active" : ""}`} aria-current={activeSection === "#controls" ? "page" : undefined}><ShieldCheck size={17}/>{t("العهد والتسويات","Controls & reconciliation")}</a>}
            {(can("organization:write") || can("users:write") || can("periods:write")) && <a href="#administration" className={`nav-link${activeSection === "#administration" ? " active" : ""}`} aria-current={activeSection === "#administration" ? "page" : undefined}><Users size={17}/>{t("الإدارة","Administration")}</a>}
            <div className="sidebar-footer"><span className="online-dot"/>{t("اتصال آمن","Secure session")}</div>
          </aside>
          <div className="welcome" id="overview">
            <div><span className="eyebrow">{t("مساحة العمل", "WORKSPACE")}</span><h1>{t("مرحباً، ", "Welcome, ")}{user.username}</h1><p>{t("تم تسجيل الدخول بنجاح إلى منظومة الأصول.", "You are signed in to the fixed-assets workspace.")}</p></div>
            <button className="secondary-button" onClick={() => void signOut()}><LogOut size={16} />{t("تسجيل الخروج", "Sign out")}</button>
          </div>
          {error && <div className="error workspace-message" role="alert">{error}</div>}
          {notice && <div className="success workspace-message" role="status">{notice}</div>}
          <div className="module-grid">
            <article><Building2 /><h3>{t("الكيانات والفروع", "Entities & branches")}</h3><p>{t("إدارة الهيكل التنظيمي", "Manage organizational structure")}</p></article>
            <article><Users /><h3>{t("المستخدمون والصلاحيات", "Users & permissions")}</h3><p>{t("التحكم في الوصول حسب الدور", "Role-based access control")}</p></article>
            <article><CalendarDays /><h3>{t("الفترات المحاسبية", "Accounting periods")}</h3><p>{t("إدارة فتح وإغلاق الفترات", "Manage period opening and closing")}</p></article>
          </div>

          <div className="admin-grid" id="administration">
            {can("organization:write") && (
              <form className="admin-card" onSubmit={e => submitAction(e, async () => {
                await request<Entity>("/api/admin/legal-entities", { method: "POST", body: JSON.stringify({ code: entityCode, name: entityName, functional_currency: currency }) });
                setEntityCode(""); setEntityName("");
              })}>
                <h2>{t("إضافة كيان قانوني", "Add legal entity")}</h2>
                <label htmlFor="entity-code">{t("رمز الكيان", "Entity code")}</label><input id="entity-code" value={entityCode} onChange={e => setEntityCode(e.target.value)} required maxLength={20} />
                <label htmlFor="entity-name">{t("اسم الكيان", "Entity name")}</label><input id="entity-name" value={entityName} onChange={e => setEntityName(e.target.value)} required maxLength={200} />
                <label htmlFor="currency">{t("العملة الوظيفية", "Functional currency")}</label><input id="currency" value={currency} onChange={e => setCurrency(e.target.value.toUpperCase())} required minLength={3} maxLength={3} />
                <button className="primary-button">{t("حفظ الكيان", "Save entity")}</button>
              </form>
            )}

            {can("organization:write") && (
              <form className="admin-card" onSubmit={e => submitAction(e, async () => {
                await request<Branch>("/api/admin/branches", { method: "POST", body: JSON.stringify({ legal_entity_id: selectedEntity, code: branchCode, name: branchName }) });
                setBranchCode(""); setBranchName("");
              })}>
                <h2>{t("إضافة فرع", "Add branch")}</h2>
                <label htmlFor="branch-entity">{t("الكيان القانوني", "Legal entity")}</label>
                <select id="branch-entity" value={selectedEntity} onChange={e => setSelectedEntity(e.target.value)} required>
                  {entities.map(entity => <option key={entity.id} value={entity.id}>{entity.code} — {entity.name}</option>)}
                </select>
                <label htmlFor="branch-code">{t("رمز الفرع", "Branch code")}</label><input id="branch-code" value={branchCode} onChange={e => setBranchCode(e.target.value)} required maxLength={20} />
                <label htmlFor="branch-name">{t("اسم الفرع", "Branch name")}</label><input id="branch-name" value={branchName} onChange={e => setBranchName(e.target.value)} required maxLength={200} />
                <button className="primary-button" disabled={!entities.length}>{t("حفظ الفرع", "Save branch")}</button>
              </form>
            )}

            {can("periods:write") && (
              <form className="admin-card" onSubmit={e => submitAction(e, async () => {
                await request<Period>("/api/admin/accounting-periods", { method: "POST", body: JSON.stringify({ legal_entity_id: selectedEntity, code: periodCode, starts_on: periodStart, ends_on: periodEnd }) });
                setPeriodCode(""); setPeriodStart(""); setPeriodEnd("");
              })}>
                <h2>{t("إنشاء فترة محاسبية", "Create accounting period")}</h2>
                <label htmlFor="period-entity">{t("الكيان القانوني", "Legal entity")}</label>
                <select id="period-entity" value={selectedEntity} onChange={e => setSelectedEntity(e.target.value)} required>
                  {entities.map(entity => <option key={entity.id} value={entity.id}>{entity.code} — {entity.name}</option>)}
                </select>
                <label htmlFor="period-code">{t("رمز الفترة", "Period code")}</label><input id="period-code" value={periodCode} onChange={e => setPeriodCode(e.target.value)} required />
                <label htmlFor="period-start">{t("تاريخ البداية", "Start date")}</label><input id="period-start" type="date" value={periodStart} onChange={e => setPeriodStart(e.target.value)} required />
                <label htmlFor="period-end">{t("تاريخ النهاية", "End date")}</label><input id="period-end" type="date" value={periodEnd} onChange={e => setPeriodEnd(e.target.value)} required />
                <button className="primary-button" disabled={!entities.length}>{t("حفظ الفترة", "Save period")}</button>
              </form>
            )}

            {can("users:write") && (
              <form className="admin-card" onSubmit={e => submitAction(e, async () => {
                await request("/api/admin/users", { method: "POST", body: JSON.stringify({ username: newUsername, password: newPassword, role: newRole, legal_entity_ids: selectedEntity ? [selectedEntity] : [] }) });
                setNewUsername(""); setNewPassword("");
              })}>
                <h2>{t("إنشاء مستخدم", "Create user")}</h2>
                <label htmlFor="new-user">{t("اسم المستخدم", "Username")}</label><input id="new-user" value={newUsername} onChange={e => setNewUsername(e.target.value)} required minLength={3} maxLength={80} />
                <label htmlFor="new-password">{t("كلمة المرور (12 حرفاً على الأقل)", "Password (12+ characters)")}</label><input id="new-password" type="password" value={newPassword} onChange={e => setNewPassword(e.target.value)} required minLength={12} />
                <label htmlFor="new-role">{t("الدور", "Role")}</label>
                <select id="new-role" value={newRole} onChange={e => setNewRole(e.target.value)}>
                  <option value="asset_accountant">asset_accountant</option><option value="branch_officer">branch_officer</option><option value="auditor">auditor</option><option value="administrator">administrator</option>
                </select>
                <p className="field-hint">{t("سيُمنح المستخدم الوصول إلى الكيان المحدد أعلاه فقط.", "The user will receive access only to the selected entity.")}</p>
                <button className="primary-button">{t("إنشاء المستخدم", "Create user")}</button>
              </form>
            )}
          </div>


          {can("assets:read") && (
            <section className="asset-workspace" id="assets">
              <div className="section-heading"><div><span className="eyebrow">{t("إدارة الأصول", "ASSET MANAGEMENT")}</span><h2><Package size={20} />{t("سجل الأصول الثابتة", "Fixed asset register")}</h2></div></div>
              {can("assets:write") && (
                <form className="asset-form" onSubmit={e => submitAction(e, async () => {
                  await request("/api/assets", { method: "POST", body: JSON.stringify({ legal_entity_id: selectedEntity, category_id: assetCategoryId, branch_id: assetBranchId, asset_tag: assetTag, name: assetName, acquisition_date: assetAcquisitionDate, in_service_date: assetServiceDate, acquisition_cost: assetCost, residual_value: assetResidual, useful_life_months: Number(assetLife), status: "active" }) });
                  setAssetTag(""); setAssetName(""); setAssetCost(""); setAssetResidual("0");
                  await refreshWorkspace();
                })}>
                  <h3>{t("تسجيل أصل جديد", "Register an asset")}</h3>
                  <div className="asset-fields">
                    <label>{t("رقم الأصل", "Asset tag")}<input value={assetTag} onChange={e=>setAssetTag(e.target.value)} required /></label>
                    <label>{t("اسم الأصل", "Asset name")}<input value={assetName} onChange={e=>setAssetName(e.target.value)} required /></label>
                    <label>{t("التصنيف", "Category")}<select value={assetCategoryId} onChange={e=>setAssetCategoryId(e.target.value)} required>{assetCategories.map(x=><option key={x.id} value={x.id}>{x.code} — {x.name}</option>)}</select></label>
                    <label>{t("الفرع", "Branch")}<select value={assetBranchId} onChange={e=>setAssetBranchId(e.target.value)} required>{branches.filter(x=>x.legal_entity_id===selectedEntity).map(x=><option key={x.id} value={x.id}>{x.code} — {x.name}</option>)}</select></label>
                    <label>{t("تاريخ الاقتناء", "Acquisition date")}<input type="date" value={assetAcquisitionDate} onChange={e=>setAssetAcquisitionDate(e.target.value)} required /></label>
                    <label>{t("تاريخ بدء الاستخدام", "In-service date")}<input type="date" value={assetServiceDate} onChange={e=>setAssetServiceDate(e.target.value)} required /></label>
                    <label>{t("تكلفة الاقتناء", "Acquisition cost")}<input type="number" min="0.0001" step="0.0001" value={assetCost} onChange={e=>setAssetCost(e.target.value)} required /></label>
                    <label>{t("القيمة المتبقية", "Residual value")}<input type="number" min="0" step="0.0001" value={assetResidual} onChange={e=>setAssetResidual(e.target.value)} required /></label>
                    <label>{t("العمر الإنتاجي (بالأشهر)", "Useful life (months)")}<input type="number" min="1" value={assetLife} onChange={e=>setAssetLife(e.target.value)} required /></label>
                  </div>
                  <button className="primary-button" disabled={!selectedEntity || !assetCategories.length || !branches.some(x=>x.legal_entity_id===selectedEntity)}>{t("حفظ الأصل", "Save asset")}</button>
                </form>
              )}
              {can("assets:write") && (
                <div className="asset-tools">
                  <form className="category-form" onSubmit={e=>submitAction(e,async()=>{
                    await request("/api/asset-categories",{method:"POST",body:JSON.stringify({legal_entity_id:selectedEntity,code:categoryCode,name:categoryName,default_useful_life_months:Number(categoryLife)})});
                    setCategoryCode("");setCategoryName("");await refreshWorkspace();
                  })}>
                    <h3>{t("إضافة تصنيف", "Add category")}</h3>
                    <input aria-label={t("رمز التصنيف","Category code")} placeholder={t("رمز التصنيف","Category code")} value={categoryCode} onChange={e=>setCategoryCode(e.target.value)} required />
                    <input aria-label={t("اسم التصنيف","Category name")} placeholder={t("اسم التصنيف","Category name")} value={categoryName} onChange={e=>setCategoryName(e.target.value)} required />
                    <input aria-label={t("العمر الافتراضي بالأشهر","Default useful life months")} type="number" min="1" value={categoryLife} onChange={e=>setCategoryLife(e.target.value)} required />
                    <button className="secondary-button">{t("حفظ التصنيف","Save category")}</button>
                  </form>
                  <form className="import-form" onSubmit={e=>submitAction(e,async()=>{
                    if(!importFile) throw new Error(t("اختر ملفاً أولاً","Choose a file first"));
                    const body=new FormData();body.append("legal_entity_id",selectedEntity);body.append("file",importFile);
                    const result=await request<ImportPreview>("/api/imports/assets/preview",{method:"POST",body});
                    setImportPreview(result);setImportSummary(null);
                  })}>
                    <h3><Upload size={17}/>{t("استيراد افتتاحي من Excel أو CSV","Opening import from Excel or CSV")}</h3>
                    <input type="file" accept=".csv,.xlsx,.xls" onChange={e=>setImportFile(e.target.files?.[0]??null)} required />
                    <button className="secondary-button" disabled={!selectedEntity || !importFile}>{t("معاينة والتحقق","Preview and validate")}</button>
                  </form>
                </div>
              )}
              <form className="asset-search" onSubmit={e=>{e.preventDefault();setAssetPage(1);void runAction(async()=>{const page=await request<{items:Asset[];total:number}>("/api/assets?legal_entity_id="+selectedEntity+"&page="+assetPage+"&page_size=25&branch_id="+assetBranchFilter+"&category_id="+assetCategoryFilter+"&status="+assetStatusFilter+"&search="+encodeURIComponent(assetSearch));setAssetRows(page.items);setAssetTotal(page.total);});}}>
                <Search size={18}/><select aria-label={t("الفرع","Branch filter")} value={assetBranchFilter} onChange={e=>setAssetBranchFilter(e.target.value)}><option value="">{t("كل الفروع","All branches")}</option>{branches.filter(x=>x.legal_entity_id===selectedEntity).map(x=><option key={x.id} value={x.id}>{x.name}</option>)}</select><select aria-label={t("التصنيف","Category filter")} value={assetCategoryFilter} onChange={e=>setAssetCategoryFilter(e.target.value)}><option value="">{t("كل التصنيفات","All categories")}</option>{assetCategories.map(x=><option key={x.id} value={x.id}>{x.name}</option>)}</select><select aria-label={t("الحالة","Status filter")} value={assetStatusFilter} onChange={e=>setAssetStatusFilter(e.target.value)}><option value="">{t("كل الحالات","All statuses")}</option><option value="active">active</option><option value="in_storage">in_storage</option><option value="retired">retired</option></select><input value={assetSearch} onChange={e=>setAssetSearch(e.target.value)} placeholder={t("ابحث بالرقم أو الاسم أو الرقم التسلسلي أو التصنيف","Search tag, name, serial or category")}/><button className="secondary-button">{t("بحث","Search")}</button>
              </form>
              <div className="asset-table-wrap"><table className="asset-table" aria-label={t("جدول سجل الأصول", "Asset register table")}><thead><tr><th scope="col">{t("رقم الأصل","Asset tag")}</th><th scope="col">{t("الاسم","Name")}</th><th scope="col">{t("التصنيف","Category")}</th><th scope="col">{t("التكلفة","Cost")}</th><th scope="col">{t("العمر بالأشهر","Life (months)")}</th><th scope="col">{t("الحالة","Status")}</th></tr></thead><tbody>{assetRows.map(x=><tr key={x.id}><td>{x.asset_tag}</td><td>{x.name}</td><td>{x.category_code}</td><td>{x.acquisition_cost}</td><td>{x.useful_life_months}</td><td>{x.status}</td></tr>)}{!assetRows.length&&<tr><td colSpan={6}>{t("لا توجد أصول مطابقة.","No matching assets.")}</td></tr>}</tbody></table></div>
              <div className="asset-pagination"><span>{t("إجمالي السجلات: ","Total records: ")}{assetTotal}</span><button className="secondary-button" disabled={assetPage<=1} onClick={()=>{const next=assetPage-1;setAssetPage(next);void runAction(async()=>{const p=await request<{items:Asset[];total:number}>("/api/assets?legal_entity_id="+selectedEntity+"&page="+next+"&page_size=25&branch_id="+assetBranchFilter+"&status="+assetStatusFilter+"&search="+encodeURIComponent(assetSearch));setAssetRows(p.items);setAssetTotal(p.total);});}}>{t("السابق","Previous")}</button><span>{assetPage}</span><button className="secondary-button" disabled={assetPage*25>=assetTotal} onClick={()=>{const next=assetPage+1;setAssetPage(next);void runAction(async()=>{const p=await request<{items:Asset[];total:number}>("/api/assets?legal_entity_id="+selectedEntity+"&page="+next+"&page_size=25&branch_id="+assetBranchFilter+"&status="+assetStatusFilter+"&search="+encodeURIComponent(assetSearch));setAssetRows(p.items);setAssetTotal(p.total);});}}>{t("التالي","Next")}</button></div>
              {importPreview && <div className="import-preview"><h3>{t("نتيجة المعاينة","Import preview")} · {importPreview.total_rows}</h3><p>{t("مقبول: ","Accepted: ")}{importPreview.accepted_rows} · {t("مرفوض: ","Rejected: ")}{importPreview.rejected_rows}</p><div className="import-errors">{importPreview.rows.filter(x=>x.status==="rejected").slice(0,10).map(x=><p key={x.row_number}>{t("السطر ","Row ")}{x.row_number}: {x.errors.join("، ")}</p>)}</div><button className="primary-button" disabled={!importPreview.accepted_rows} onClick={()=>void runAction(async()=>{const summary=await request<{created_count:number;skipped_count:number;rejected_count:number}>("/api/imports/assets/"+importPreview.batch_id+"/confirm",{method:"POST"});setImportSummary(summary);setImportPreview(null);await refreshWorkspace();})}>{t("اعتماد السجلات المقبولة","Confirm accepted rows")}</button></div>}
              {importSummary&&<p className="success">{t("تم الاستيراد: ","Imported: ")}{importSummary.created_count} · {t("متجاوز: ","Skipped: ")}{importSummary.skipped_count} · {t("مرفوض: ","Rejected: ")}{importSummary.rejected_count}</p>}
            </section>
          )}

          <AccountingWorkspace entityId={selectedEntity} periods={periods} assets={assetRows} permissions={user.permissions} english={english} />
          <LifecycleWorkspace entityId={selectedEntity} periods={periods} branches={branches} assets={assetRows} permissions={user.permissions} currentUserId={user.id} english={english} />
          <ControlWorkspace entityId={selectedEntity} branches={branches} periods={periods} assets={assetRows} permissions={user.permissions} english={english} />

          <div className="data-grid">
            <section className="data-card"><h2>{t("الكيانات القانونية", "Legal entities")}</h2>{entities.length ? entities.map(x => <div className="data-row" key={x.id}><b>{x.code}</b><span>{x.name}</span><small>{x.functional_currency}</small></div>) : <p>{t("لا توجد كيانات متاحة.", "No entities available.")}</p>}</section>
            <section className="data-card"><h2>{t("الفروع", "Branches")}</h2>{branches.length ? branches.map(x => <div className="data-row" key={x.id}><b>{x.code}</b><span>{x.name}</span></div>) : <p>{t("لا توجد فروع بعد.", "No branches yet.")}</p>}</section>
            <section className="data-card"><h2>{t("الفترات المحاسبية", "Accounting periods")}</h2>{periods.length ? periods.map(x => <div className="data-row period-row" key={x.id}><span><b>{x.code}</b><small>{x.starts_on} — {x.ends_on}</small></span><span className={x.status === "closed" ? "status-closed" : "status-open"}>{x.status}</span>{x.status === "open" && can("periods:write") && <button className="text-button" onClick={() => void runAction(async () => { await request(`/api/admin/accounting-periods/${x.id}/close`, { method: "POST" }); })}>{t("إغلاق", "Close")}</button>}</div>) : <p>{t("لا توجد فترات بعد.", "No periods yet.")}</p>}</section>
          </div>
          <p className="permission-note">{t("الصلاحيات الفعلية لحسابك: ", "Your effective permissions: ")}{user.permissions.join("، ") || t("لا توجد صلاحيات", "No permissions")}</p>
        </section>
      )}
      <footer>© {new Date().getFullYear()} Momken · {t("إدارة الأصول الثابتة", "Fixed Asset Management")}</footer>
    </main>
  );
}
