export const locales = ['zh-cn', 'en'] as const;
export type Locale = typeof locales[number];
export type Text = Record<Locale, string>;

export const b = (en: string, zh: string): Text => ({ en, 'zh-cn': zh });
export const t = (text: Text, lang: Locale): string => text[lang];

export const asset = (path: string): string => {
  const base = import.meta.env.BASE_URL.endsWith('/')
    ? import.meta.env.BASE_URL
    : `${import.meta.env.BASE_URL}/`;
  return `${base}${path.replace(/^\/+/, '')}`;
};

export const url = (lang: Locale, slug = ''): string =>
  asset(`${lang}/${slug ? `${slug.replace(/^\/+|\/+$/g, '')}/` : ''}`);

export const formatChapter = (num: number, lang: Locale): string => {
  if (num === 0) return t(ui.usageGuide, lang);
  const padded = String(num).padStart(2, '0');
  return lang === 'zh-cn' ? `第 ${padded} 章` : `Chapter ${padded}`;
};

export const chapterTitle = ({ chapter, title }: { chapter: number; title: string }): string =>
  chapter === 0 ? title : `${String(chapter).padStart(2, '0')} · ${title}`;

export const links = {
  website: 'https://hagency.org/',
  desktopRepo: 'https://github.com/hagency-org/hagency-desktop',
  serverRepo: 'https://github.com/hagency-org/hagency-server',
  releases: 'https://github.com/hagency-org/hagency-desktop/releases',
};

export const bookMeta = {
  version: 'v0.5.0-rc.22',
  updated: '2026-12-15',
  title: b('Hagency Usage & Deployment Docs', 'Hagency 使用与部署文档'),
  shortTitle: b('Usage & Deployment Docs', '使用与部署文档'),
  eyebrow: b('HAGENCY DOCS · v0.5.0-rc.22', 'HAGENCY DOCS · v0.5.0-rc.22'),
  heroTitle: b('Hagency Usage & Deployment Docs', 'Hagency 使用与部署文档'),
  heroSubtitle: b(
    'Pick your deployment or usage mode below, then click any module on the overall architecture diagram to jump straight to its documentation.',
    '先按场景选择你的使用或部署模式，再直接点击下方整体架构图中的任意模块进入对应章节。',
  ),
  heroDescription: b(
    'Complete usage and deployment documentation for Hagency Server and Hagency Desktop v0.5.0-rc.22.',
    'Hagency Server 私有化部署与 Hagency Desktop v0.5.0-rc.22 完整使用与运维文档。',
  ),
};

export type PartId = 'part-1' | 'part-2' | 'part-3' | 'part-4';

export interface PartDef {
  id: PartId;
  number: string;
  color: 'teal' | 'blue' | 'amber';
  title: Text;
  description: Text;
}

export const parts: PartDef[] = [
  {
    id: 'part-1',
    number: '01',
    color: 'teal',
    title: b('Deployment & Setup', '部署指南'),
    description: b(
      'Architecture boundaries, self-hosting Hagency Server, installing Desktop, Pasion auth, and local CLI hosting.',
      '架构职责边界、Hagency Server 自托管部署、Desktop 安装登录与本机 4 大 CLI 托管。',
    ),
  },
  {
    id: 'part-2',
    number: '02',
    color: 'blue',
    title: b('Core Usage', '核心使用'),
    description: b(
      'Create your first personal Agent, set up Agent Spaces with shared folders, 3-layer limits, and daily run controls.',
      '创建首个个人 Agent、配置共享目录 Agent 空间、三层限额审批与日常运行控制。',
    ),
  },
  {
    id: 'part-3',
    number: '03',
    color: 'amber',
    title: b('Team Playbook & Pools', '团队实战与资源池'),
    description: b(
      'End-to-end 5-Agent engineering sprint playbook and cross-user capacity sharing via resource pools.',
      '5 个 Agent 并行完成完整研发的实战剧本，以及资源池发布、准入与跨人申请闭环。',
    ),
  },
  {
    id: 'part-4',
    number: '04',
    color: 'teal',
    title: b('Operations & Reference', '运维排障与速查'),
    description: b(
      'Lifecycle controls, idempotent outage recovery, troubleshooting tree, env vars, and shortcuts.',
      '启停退役生命周期、断网幂等恢复、常见报错分诊树，以及高频入口、环境变量与快捷键。',
    ),
  },
];

export type ModeId = 'local' | 'team' | 'pool' | 'self-hosted';

export interface HagencyMode {
  id: ModeId;
  icon: string;
  accent: 'blue' | 'amber' | 'teal';
  category: Text;
  title: Text;
  tagline: Text;
  entrySlug: string;
  cta: Text;
  archNodes: string[];
}

export const hagencyModes: HagencyMode[] = [
  {
    id: 'local',
    icon: 'chat',
    accent: 'blue',
    category: b('Usage · Solo', '使用 · 个人'),
    title: b('Local Personal', '个人本地模式'),
    tagline: b(
      'Connect an existing server and drive your signed-in local CLIs in private chat.',
      '连已有服务端，私聊直驱本机已登录 CLI。',
    ),
    entrySlug: '05-create-first-agent',
    cta: b('Quick start', '快速上手'),
    archNodes: ['overview', 'desktop', 'hosting', 'personal-agent', 'run-control'],
  },
  {
    id: 'team',
    icon: 'people',
    accent: 'amber',
    category: b('Usage · Team', '使用 · 团队'),
    title: b('Multi-Agent Team', '多 Agent 团队协作'),
    tagline: b(
      'Share one repo folder across role rooms with quota caps and approval cards.',
      '共享项目目录，多角色并行开发与卡片审批。',
    ),
    entrySlug: '09-multi-agent-team-scenario',
    cta: b('Team guide', '团队实战'),
    archNodes: ['desktop', 'spaces', 'team-sprint', 'policy', 'hosting', 'run-control', 'recovery'],
  },
  {
    id: 'pool',
    icon: 'fleet',
    accent: 'teal',
    category: b('Usage · Sharing', '使用 · 共享'),
    title: b('Resource Pools', '资源池共享模式'),
    tagline: b(
      'Publish local CLI capacity with allowlists; teammates run sandboxed Agents.',
      '共享本机算力额度，协作者免装 CLI 沙箱运行。',
    ),
    entrySlug: '10-resource-pools',
    cta: b('Pool guide', '资源池指南'),
    archNodes: ['desktop', 'server', 'policy', 'pools', 'hosting', 'recovery'],
  },
  {
    id: 'self-hosted',
    icon: 'network',
    accent: 'teal',
    category: b('Deploy · Private', '部署 · 私有化'),
    title: b('Self-Hosted Server', '企业自托管模式'),
    tagline: b(
      'Deploy the single-process Rust server with PostgreSQL and TLS on your own infra.',
      '私有部署单进程 Server、PostgreSQL 三库与 TLS。',
    ),
    entrySlug: '02-deploy-server',
    cta: b('Deploy guide', '部署指南'),
    archNodes: ['overview', 'server', 'desktop', 'policy', 'pools', 'hosting', 'recovery', 'quick-ref'],
  },
];

export interface ArchNodeDef {
  id: string;
  slug: string;
  title: Text;
  sub: Text;
  accent: 'blue' | 'amber' | 'teal' | 'muted';
}

export interface ArchColumnDef {
  id: string;
  title: Text;
  accent: 'blue' | 'amber' | 'teal';
  dashed?: boolean;
  nodes: ArchNodeDef[];
}

export const archColumns: ArchColumnDef[] = [
  {
    id: 'client',
    title: b('Client & Rooms', '客户端与协作房间'),
    accent: 'blue',
    nodes: [
      {
        id: 'desktop',
        slug: '03-install-and-signin',
        title: b('Desktop & Pasion Auth', 'Desktop 安装与登录'),
        sub: b('Install · Multi-account · E2EE', '安装包 · 多账号 · E2EE'),
        accent: 'blue',
      },
      {
        id: 'spaces',
        slug: '06-projects-spaces-rooms',
        title: b('Agent Spaces & Folders', 'Agent 空间与共享目录'),
        sub: b('Shared repo · Room bindings', '共享仓库 · 房间绑定'),
        accent: 'blue',
      },
      {
        id: 'team-sprint',
        slug: '09-multi-agent-team-scenario',
        title: b('Multi-Agent Sprint', '多 Agent 协作实战'),
        sub: b('Role rooms · Parallel delivery', '角色分工 · 并行交付'),
        accent: 'amber',
      },
    ],
  },
  {
    id: 'server-plane',
    title: b('Hagency Server', 'Hagency Server'),
    accent: 'amber',
    nodes: [
      {
        id: 'server',
        slug: '02-deploy-server',
        title: b('Server Self-Hosting', '服务端私有化部署'),
        sub: b('Palpo + Pasion · PostgreSQL · TLS', 'Palpo + Pasion · 三库 + TLS'),
        accent: 'amber',
      },
      {
        id: 'policy',
        slug: '07-quotas-permissions-approvals',
        title: b('Quotas & Approvals', '额度、权限与审批卡'),
        sub: b('3-layer caps · Approval cards', '三层限额 · 精确审批'),
        accent: 'amber',
      },
      {
        id: 'pools',
        slug: '10-resource-pools',
        title: b('Resource Pools', '共享算力资源池'),
        sub: b('Allowlists · Admission · Quotas', '白名单 · 准入 · 申请审批'),
        accent: 'teal',
      },
    ],
  },
  {
    id: 'local-exec',
    title: b('Your Computer · No Keys Up', '你的电脑 · 零密钥上传'),
    accent: 'teal',
    dashed: true,
    nodes: [
      {
        id: 'hosting',
        slug: '04-local-hosting-and-clis',
        title: b('Local Hosting & CLIs', '本机托管与 4 大 CLI'),
        sub: b('Codex · Claude · Octos · agy', 'Codex · Claude · Octos · agy'),
        accent: 'teal',
      },
      {
        id: 'personal-agent',
        slug: '05-create-first-agent',
        title: b('Personal Local Agent', '创建个人本地 Agent'),
        sub: b('Direct DM · No Project needed', '私聊直驱 · 无需先建项目'),
        accent: 'teal',
      },
      {
        id: 'run-control',
        slug: '08-daily-agent-collaboration',
        title: b('Run Control & Export', '运行控制与成果导出'),
        sub: b('Add mid-run · Stop · MD / PDF', '追加指令 · 停止 · 导出'),
        accent: 'blue',
      },
    ],
  },
];

export const archFooterNodes: ArchNodeDef[] = [
  {
    id: 'overview',
    slug: '01-overview',
    title: b('Boundaries & Workspaces', '本地与服务端职责边界'),
    sub: b('Client vs Daemon vs Server', '三层分工与角色视角'),
    accent: 'teal',
  },
  {
    id: 'recovery',
    slug: '11-lifecycle-recovery-troubleshooting',
    title: b('Lifecycle & Troubleshooting', '启停退役、恢复与排障'),
    sub: b('Idempotent resume · Triage tree', '幂等恢复 · 常见报错分诊'),
    accent: 'muted',
  },
  {
    id: 'quick-ref',
    slug: '12-quick-reference',
    title: b('Quick Reference', '速查表、环境变量与快捷键'),
    sub: b('UI paths · CLI versions · Hotkeys', '常用入口 · 最低版本 · 快捷键'),
    accent: 'muted',
  },
];

export const ui = {
  bookBadge: b('Usage & Deployment', '使用与部署文档'),
  cover: b('Docs Home', '文档首页'),
  deployGuide: b('Deployment', '部署指南'),
  usageGuide: b('Quick Start', '入门手册'),
  startReading: b('Start Deployment', '开始部署'),
  startUsage: b('Get started with Desktop', '入门手册 · 从下载开始'),
  quickRef: b('Reference', '速查表'),
  website: b('hagency.org', '官网'),
  chaptersLabel: b('Documentation', '文档目录'),
  onThisPage: b('On this page', '本页目录'),
  flowOverview: b('Workflow diagram', '流程图总览'),
  flowOverviewSub: b(
    'Click any step or arrow to inspect UI entries, commands & tips; scroll below for the full step-by-step guide.',
    '点击节点或连线可查看界面入口、命令与要点；流程图下方为完整操作步骤与说明。',
  ),
  readingTime: b('min', '分钟'),
  previousChapter: b('Previous', '上一章'),
  nextChapter: b('Next', '下一章'),
  search: b('Search docs & flows…', '搜索部署、场景或排障…'),
  searchTitle: b('Search documentation', '搜索文档'),
  searchPlaceholder: b('Search deployment, Agent setup, quotas, errors…', '搜索部署命令、Agent 配置、额度或报错…'),
  searchHint: b('Jump straight to any deployment guide, usage workflow, or troubleshooting entry.', '直达任意部署指南、使用流程或排障条目。'),
  noResults: b('No matching docs. Try “Docker”, “Agent”, “quota”, “Space” or “pool”.', '没有找到匹配内容，试试“Docker”、“Agent”、“额度”、“空间”或“资源池”。'),
  close: b('Close', '关闭'),
  theme: b('Toggle color theme', '切换明暗主题'),
  language: b('Switch to Chinese', '切换到英文'),
  menu: b('Open docs menu', '打开文档目录'),
  skip: b('Skip to content', '跳转到正文'),
  copy: b('Copy', '复制'),
  copied: b('Copied', '已复制'),
  openImage: b('Zoom screenshot', '点击放大查看'),
  original: b('Open original', '打开原图'),
  actual: b('Actual size', '实际大小'),
  fit: b('Fit to width', '适应宽度'),
  loading: b('Loading image…', '正在加载图片…'),
  imageError: b('Could not load image. Open the original file instead.', '图片加载失败，请打开原图查看。'),
  next: b('Next step', '下一步'),
  previous: b('Previous', '上一步'),
  replay: b('Replay', '重新演示'),
  step: b('Step', '步骤'),
  partsTitle: b('Complete Documentation', '完整文档目录'),
  masterFlowTitle: b('Interactive Workflow Diagrams', '场景交互流程图'),
  screenshotsHeading: b('Interface previews', '界面参考截图'),
  flowFallbackNote: b('Interactive flowchart requires JavaScript. Below are the steps in this workflow:', '交互式流程图需要启用 JavaScript，以下为本流程核心步骤：'),
  footerTagline: b('Open tools. Shared conversations. Human direction.', '开放工具，共同协作，由人掌舵。'),
  footerNote: b(
    'Maintained inside hagency-desktop · Visual language shared with hagency.org · Verified on v0.5.0-rc.22.',
    '维护于 hagency-desktop 仓库 · 沿用 hagency.org 视觉规范 · 基于 v0.5.0-rc.22 实测与部署指南整理。',
  ),
  editOnGithub: b('Source on GitHub', '查看 Markdown 源码'),
  backToCover: b('Back to Docs Home', '返回文档首页'),
};
