import { useEffect, useState, type FormEvent } from "react";
import { Building2, CalendarDays, Languages, LockKeyhole, LogOut, ShieldCheck, Users } from "lucide-react";

type User = { id: string; username: string; permissions: string[] };
type Entity = { id: string; code: string; name: string; functional_currency: string };
type Branch = { id: string; legal_entity_id: string; code: string; name: string };
type Period = { id: string; legal_entity_id: string; code: string; starts_on: string; ends_on: string; status: string };
const api = import.meta.env.VITE_API_URL ?? "";

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const response = await fetch(`${api}${path}`, {
    credentials: "include",
    ...init,
    headers: { ...(init.body ? { "Content-Type": "application/json" } : {}), ...init.headers },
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
  const [entities, setEntities] = useState<Entity[]>([]);
  const [branches, setBranches] = useState<Branch[]>([]);
  const [periods, setPeriods] = useState<Period[]>([]);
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
  }

  useEffect(() => {
    request<User>("/api/auth/me").then(setUser).catch(() => setUser(null));
  }, []);

  useEffect(() => {
    if (user) refreshWorkspace().catch((cause) => setError(cause instanceof Error ? cause.message : "Unable to load workspace"));
  }, [user]);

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
          <div className="welcome">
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

          <div className="admin-grid">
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
