import { useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  ArrowUpRight,
  Boxes,
  File,
  FileAudio,
  FileImage,
  FileText,
  FileVideo,
  FolderKanban,
  FolderOpen,
  Plus,
  Search,
} from "lucide-react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { listItems, listSessions, type Item, type Session } from "../lib/ipc";
import { useLocale } from "../lib/i18n";
import { useAppStore } from "../store/app";

type ArtifactReference = {
  id: string;
  filename: string;
  mimeType: string | null;
  sessionId: string;
  sessionTitle: string;
  createdAtMs: number;
};

export function ProjectsFeaturePage() {
  const { t } = useLocale();
  const [search, setSearch] = useState("");
  const workspacePath = useAppStore((state) => state.workspacePath);
  const setWorkspacePath = useAppStore((state) => state.setWorkspacePath);
  const setPage = useAppStore((state) => state.setPage);

  const { data: sessions = [] } = useQuery({
    queryKey: ["sessions"],
    queryFn: () => listSessions(500, 0),
  });

  // 选完文件夹落在欢迎页（Composer 按模式显示工作区提示），不再跳编辑器
  // 空文件页；取消选择保持静默不导航。
  const openProject = async () => {
    try {
      const selected = await openDialog({ directory: true, multiple: false });
      const path = Array.isArray(selected) ? selected[0] : selected;
      if (!path) return;
      setWorkspacePath(path);
      setPage("welcome");
    } catch {
      return;
    }
  };

  const projectName = workspacePath?.split(/[\\/]/).filter(Boolean).pop() ?? "";
  const query = search.trim().toLocaleLowerCase();
  const projectMatches = Boolean(workspacePath) && (!query || projectName.toLocaleLowerCase().includes(query) || workspacePath!.toLocaleLowerCase().includes(query));
  const relatedSessionCount = workspacePath
    ? sessions.filter((session) => !session.is_archived && session.workspace_id === workspacePath).length
    : 0;

  return (
    <main className="sidebar-library-page" aria-labelledby="projects-page-title">
      <div className="sidebar-library-inner">
        <header className="sidebar-library-header">
          <h1 id="projects-page-title">{t("projects")}</h1>
          <button type="button" className="sidebar-library-primary" onClick={() => void openProject()}>
            <Plus size={15} aria-hidden="true" />
            {t("newProject")}
          </button>
        </header>

        <label className="sidebar-library-search">
          <Search size={17} aria-hidden="true" />
          <input value={search} onChange={(event) => setSearch(event.target.value)} placeholder={t("searchProjects")} />
        </label>

        {projectMatches ? (
          <section className="sidebar-library-list" aria-label={t("projects")}>
            <button type="button" className="sidebar-library-row" onClick={() => setPage("editor")}>
              <span className="sidebar-library-icon"><FolderKanban size={19} aria-hidden="true" /></span>
              <span className="sidebar-library-copy">
                <strong>{projectName}</strong>
                <small>{workspacePath}</small>
              </span>
              {relatedSessionCount > 0 && <span className="sidebar-library-meta">{relatedSessionCount} {t("projectSessions")}</span>}
              <ArrowUpRight size={16} aria-hidden="true" />
            </button>
          </section>
        ) : (
          <section className="sidebar-library-empty">
            <FolderOpen size={45} strokeWidth={1.35} aria-hidden="true" />
            <strong>{t("noProjects")}</strong>
            <span>{t("noProjectsHint")}</span>
            <button type="button" onClick={() => void openProject()}>{t("openProject")}</button>
          </section>
        )}
      </div>
    </main>
  );
}

export function ArtifactsFeaturePage() {
  const { locale, t } = useLocale();
  const [search, setSearch] = useState("");
  const addAttachment = useAppStore((state) => state.addAttachment);
  const setActiveSession = useAppStore((state) => state.setActiveSession);
  const notify = useAppStore((state) => state.notify);

  const { data: sessions = [] } = useQuery({
    queryKey: ["sessions"],
    queryFn: () => listSessions(80, 0),
  });

  const sessionRoots = useMemo(
    () => sessions.filter((session) => !session.is_archived && session.root_thread_id).slice(0, 32),
    [sessions],
  );
  const artifactKey = sessionRoots.map((session) => `${session.id}:${session.updated_at_ms}`).join("|");

  const { data: artifacts = [], isLoading } = useQuery({
    queryKey: ["sidebar-artifacts", artifactKey],
    enabled: sessionRoots.length > 0,
    queryFn: async () => {
      const itemsBySession = await Promise.all(
        sessionRoots.map(async (session) => ({
          session,
          items: await listItems(session.root_thread_id!, 240, 0),
        })),
      );
      return extractArtifacts(itemsBySession);
    },
  });

  const filteredArtifacts = useMemo(() => {
    const query = search.trim().toLocaleLowerCase();
    if (!query) return artifacts;
    return artifacts.filter((artifact) =>
      artifact.filename.toLocaleLowerCase().includes(query)
      || artifact.sessionTitle.toLocaleLowerCase().includes(query)
      || artifact.mimeType?.toLocaleLowerCase().includes(query),
    );
  }, [artifacts, search]);

  const prepareArtifact = async () => {
    try {
      const selected = await openDialog({ multiple: false });
      const path = Array.isArray(selected) ? selected[0] : selected;
      if (!path) return;
      addAttachment({
        id: crypto.randomUUID(),
        type: "file",
        label: path.split(/[\\/]/).pop() ?? path,
        path,
      });
      setActiveSession(null);
    } catch {
      notify("error", t("failed"));
    }
  };

  return (
    <main className="sidebar-library-page" aria-labelledby="artifacts-page-title">
      <div className="sidebar-library-inner">
        <header className="sidebar-library-header">
          <h1 id="artifacts-page-title">{t("artifacts")}</h1>
          <button type="button" className="sidebar-library-primary" onClick={() => void prepareArtifact()}>
            <Plus size={15} aria-hidden="true" />
            {t("addArtifact")}
          </button>
        </header>

        <label className="sidebar-library-search">
          <Search size={17} aria-hidden="true" />
          <input value={search} onChange={(event) => setSearch(event.target.value)} placeholder={t("searchArtifacts")} />
        </label>

        {!isLoading && filteredArtifacts.length > 0 ? (
          <section className="sidebar-library-list" aria-label={t("artifacts")}>
            {filteredArtifacts.map((artifact) => {
              const ArtifactIcon = iconForMimeType(artifact.mimeType);
              return (
                <button key={`${artifact.id}:${artifact.sessionId}`} type="button" className="sidebar-library-row" onClick={() => setActiveSession(artifact.sessionId)}>
                  <span className="sidebar-library-icon"><ArtifactIcon size={19} aria-hidden="true" /></span>
                  <span className="sidebar-library-copy">
                    <strong>{artifact.filename}</strong>
                    <small>{t("artifactSource")} {artifact.sessionTitle}</small>
                  </span>
                  <span className="sidebar-library-meta">{new Date(artifact.createdAtMs).toLocaleDateString(locale)}</span>
                  <ArrowUpRight size={16} aria-hidden="true" />
                </button>
              );
            })}
          </section>
        ) : (
          <section className="sidebar-library-empty">
            <Boxes size={45} strokeWidth={1.35} aria-hidden="true" />
            <strong>{isLoading ? t("loading") : t("noArtifacts")}</strong>
            {!isLoading && <span>{t("noArtifactsHint")}</span>}
            {!isLoading && <button type="button" onClick={() => void prepareArtifact()}>{t("prepareArtifact")}</button>}
          </section>
        )}
      </div>
    </main>
  );
}

function extractArtifacts(entries: Array<{ session: Session; items: Item[] }>): ArtifactReference[] {
  const artifacts = new Map<string, ArtifactReference>();
  for (const { session, items } of entries) {
    for (const item of items) {
      let content: unknown;
      try {
        content = JSON.parse(item.content_json);
      } catch {
        continue;
      }
      const parts: Array<{ artifact_id: string; mime_type?: string | null; filename?: string | null }> = [];
      collectArtifactReferences(content, parts);
      for (const part of parts) {
        if (artifacts.has(part.artifact_id)) continue;
        artifacts.set(part.artifact_id, {
          id: part.artifact_id,
          filename: part.filename?.trim() || fallbackArtifactName(part.mime_type),
          mimeType: part.mime_type ?? null,
          sessionId: session.id,
          sessionTitle: session.title,
          createdAtMs: item.created_at_ms,
        });
      }
    }
  }
  return [...artifacts.values()].sort((a, b) => b.createdAtMs - a.createdAtMs);
}

function collectArtifactReferences(
  value: unknown,
  output: Array<{ artifact_id: string; mime_type?: string | null; filename?: string | null }>,
) {
  if (Array.isArray(value)) {
    for (const entry of value) collectArtifactReferences(entry, output);
    return;
  }
  if (!value || typeof value !== "object") return;
  const record = value as Record<string, unknown>;
  if (record.type === "artifact_ref" && typeof record.artifact_id === "string") {
    output.push({
      artifact_id: record.artifact_id,
      mime_type: typeof record.mime_type === "string" ? record.mime_type : null,
      filename: typeof record.filename === "string" ? record.filename : null,
    });
    return;
  }
  for (const nested of Object.values(record)) collectArtifactReferences(nested, output);
}

function fallbackArtifactName(mimeType?: string | null): string {
  if (mimeType?.startsWith("image/")) return "Image";
  if (mimeType?.startsWith("audio/")) return "Audio";
  if (mimeType?.startsWith("video/")) return "Video";
  if (mimeType?.startsWith("text/")) return "Document";
  return "Artifact";
}

function iconForMimeType(mimeType: string | null) {
  if (mimeType?.startsWith("image/")) return FileImage;
  if (mimeType?.startsWith("audio/")) return FileAudio;
  if (mimeType?.startsWith("video/")) return FileVideo;
  if (mimeType?.startsWith("text/")) return FileText;
  return File;
}
