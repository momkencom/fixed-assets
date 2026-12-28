CREATE EXTENSION IF NOT EXISTS pgcrypto;
CREATE TABLE legal_entities (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(), code VARCHAR(20) NOT NULL UNIQUE,
 name VARCHAR(200) NOT NULL, functional_currency CHAR(3) NOT NULL DEFAULT 'YER',
 created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE TABLE branches (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(), legal_entity_id UUID NOT NULL REFERENCES legal_entities(id),
 code VARCHAR(20) NOT NULL, name VARCHAR(200) NOT NULL, created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
 UNIQUE(legal_entity_id,code)
);
CREATE TABLE locations (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(), branch_id UUID NOT NULL REFERENCES branches(id),
 code VARCHAR(30) NOT NULL, name VARCHAR(200) NOT NULL, UNIQUE(branch_id,code)
);
CREATE TABLE users (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(), username VARCHAR(80) NOT NULL UNIQUE,
 password_hash TEXT NOT NULL, is_active BOOLEAN NOT NULL DEFAULT TRUE, created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE TABLE user_legal_entities (
 user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
 legal_entity_id UUID NOT NULL REFERENCES legal_entities(id) ON DELETE CASCADE,
 PRIMARY KEY(user_id,legal_entity_id)
);
CREATE TABLE roles(id UUID PRIMARY KEY DEFAULT gen_random_uuid(),name VARCHAR(80) NOT NULL UNIQUE,description VARCHAR(250) NOT NULL DEFAULT '');
CREATE TABLE permissions(id UUID PRIMARY KEY DEFAULT gen_random_uuid(),name VARCHAR(100) NOT NULL UNIQUE,description VARCHAR(250) NOT NULL DEFAULT '');
CREATE TABLE user_roles(user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,role_id UUID NOT NULL REFERENCES roles(id) ON DELETE CASCADE,PRIMARY KEY(user_id,role_id));
CREATE TABLE role_permissions(role_id UUID NOT NULL REFERENCES roles(id) ON DELETE CASCADE,permission_id UUID NOT NULL REFERENCES permissions(id) ON DELETE CASCADE,PRIMARY KEY(role_id,permission_id));
CREATE TABLE sessions(id UUID PRIMARY KEY DEFAULT gen_random_uuid(),user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,token_hash CHAR(64) NOT NULL UNIQUE,expires_at TIMESTAMPTZ NOT NULL,created_at TIMESTAMPTZ NOT NULL DEFAULT NOW());
CREATE INDEX sessions_user_expiry_idx ON sessions(user_id,expires_at);
CREATE TABLE accounting_periods (
 id UUID PRIMARY KEY DEFAULT gen_random_uuid(), legal_entity_id UUID NOT NULL REFERENCES legal_entities(id),
 code VARCHAR(30) NOT NULL, starts_on DATE NOT NULL, ends_on DATE NOT NULL,
 status VARCHAR(12) NOT NULL DEFAULT 'open' CHECK(status IN('open','closed')),
 created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), CHECK(starts_on<=ends_on), UNIQUE(legal_entity_id,code)
);
INSERT INTO roles(name,description) VALUES
 ('administrator','Full system administration'),('asset_accountant','Manage asset and accounting operations'),
 ('branch_officer','Manage branch operations'),('auditor','Read-only audit access') ON CONFLICT(name) DO NOTHING;
INSERT INTO permissions(name,description) VALUES
 ('users:read','View users'),('users:write','Manage users'),
 ('organization:read','View organization'),('organization:write','Manage organization'),
 ('periods:read','View accounting periods'),('periods:write','Manage accounting periods') ON CONFLICT(name) DO NOTHING;
INSERT INTO role_permissions(role_id,permission_id) SELECT r.id,p.id FROM roles r CROSS JOIN permissions p WHERE r.name='administrator' ON CONFLICT DO NOTHING;
INSERT INTO role_permissions(role_id,permission_id) SELECT r.id,p.id FROM roles r JOIN permissions p ON p.name IN('organization:read','periods:read') WHERE r.name='auditor' ON CONFLICT DO NOTHING;
INSERT INTO role_permissions(role_id,permission_id) SELECT r.id,p.id FROM roles r JOIN permissions p ON p.name IN('organization:read','organization:write','periods:read','periods:write') WHERE r.name='asset_accountant' ON CONFLICT DO NOTHING;
INSERT INTO role_permissions(role_id,permission_id) SELECT r.id,p.id FROM roles r JOIN permissions p ON p.name IN('organization:read','periods:read') WHERE r.name='branch_officer' ON CONFLICT DO NOTHING;
