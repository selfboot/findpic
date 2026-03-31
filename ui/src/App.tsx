import { startTransition, useEffect, useState } from "react";

interface SearchSettings {
  sourceFolder: string;
  queryImages: string[];
  recursive: boolean;
  minScore: number;
  maxResults: number;
}

interface IndexSummary {
  source_root: string;
  cache_path: string;
  image_count: number;
  reused_count: number;
  updated_count: number;
  removed_count: number;
  skipped_count: number;
  built_at_unix: number;
}

interface MatchRecord {
  query_image: string;
  segment_label: string;
  segment_rect: {
    x: number;
    y: number;
    width: number;
    height: number;
  };
  score: number;
}

interface SearchResult {
  candidate_path: string;
  candidate_relative_path: string;
  best_score: number;
  total_score: number;
  match_count: number;
  matches: MatchRecord[];
}

interface SearchReport {
  source_root: string;
  query_images: string[];
  segment_count: number;
  results: SearchResult[];
}

interface SearchOutcome {
  index_summary: IndexSummary;
  report: SearchReport;
}

interface SearchBridgeResponse {
  success: boolean;
  outcome?: unknown;
  error?: string;
}

type RunPhase = "idle" | "running" | "success" | "error";

interface RunSummary {
  phase: RunPhase;
  title: string;
  detail: string;
  sourceCount: number;
  queryCount: number;
  segmentCount: number;
  resultCount: number;
}

const STORAGE_KEY = "findpic-modern-ui-settings";

const defaultSettings: SearchSettings = {
  sourceFolder: "",
  queryImages: [],
  recursive: true,
  minScore: 0.78,
  maxResults: 36,
};

const idleSummary: RunSummary = {
  phase: "idle",
  title: "等待开始",
  detail: "选择图片文件夹和待查图片后开始查找。",
  sourceCount: 0,
  queryCount: 0,
  segmentCount: 0,
  resultCount: 0,
};

const QUERY_PREVIEW_WIDTH = 148;
const QUERY_PREVIEW_HEIGHT = 104;

function loadSettings(): SearchSettings {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) {
      return defaultSettings;
    }

    const parsed = JSON.parse(raw) as Partial<SearchSettings>;
    return {
      ...defaultSettings,
      ...parsed,
      queryImages: Array.isArray(parsed.queryImages) ? parsed.queryImages : [],
    };
  } catch {
    return defaultSettings;
  }
}

function saveSettings(settings: SearchSettings) {
  window.localStorage.setItem(STORAGE_KEY, JSON.stringify(settings));
}

function basename(filePath: string) {
  return filePath.split(/[\\/]/).pop() || filePath;
}

function dirname(filePath: string) {
  const normalized = filePath.replace(/\\/g, "/");
  const index = normalized.lastIndexOf("/");
  if (index <= 0) {
    return filePath;
  }
  return normalized.slice(0, index);
}

function scoreLabel(score: number) {
  return `${(score * 100).toFixed(1)}%`;
}

function useAssetUrl(targetPath: string) {
  const [assetUrl, setAssetUrl] = useState("");

  useEffect(() => {
    let active = true;

    if (!targetPath) {
      setAssetUrl("");
      return () => {
        active = false;
      };
    }

    window.findpic
      .toFileUrl(targetPath)
      .then((url) => {
        if (active) {
          setAssetUrl(url);
        }
      })
      .catch(() => {
        if (active) {
          setAssetUrl("");
        }
      });

    return () => {
      active = false;
    };
  }, [targetPath]);

  return assetUrl;
}

function useImageNaturalSize(assetUrl: string) {
  const [imageSize, setImageSize] = useState<{ width: number; height: number } | null>(
    null
  );

  useEffect(() => {
    let active = true;

    if (!assetUrl) {
      setImageSize(null);
      return () => {
        active = false;
      };
    }

    const image = new Image();
    image.onload = () => {
      if (active) {
        setImageSize({
          width: image.naturalWidth,
          height: image.naturalHeight,
        });
      }
    };
    image.onerror = () => {
      if (active) {
        setImageSize(null);
      }
    };
    image.src = assetUrl;

    return () => {
      active = false;
      image.onload = null;
      image.onerror = null;
    };
  }, [assetUrl]);

  return imageSize;
}

function pickPrimaryMatch(matches: MatchRecord[]) {
  if (!matches.length) {
    return null;
  }

  return matches.reduce((best, current) => (current.score > best.score ? current : best));
}

function buildContainLayout(
  width: number,
  height: number,
  frameWidth: number,
  frameHeight: number
) {
  const scale = Math.min(frameWidth / width, frameHeight / height);
  const renderedWidth = width * scale;
  const renderedHeight = height * scale;

  return {
    renderedWidth,
    renderedHeight,
    offsetX: (frameWidth - renderedWidth) / 2,
    offsetY: (frameHeight - renderedHeight) / 2,
  };
}

function QueryImagePreview({
  imagePath,
  onOpen,
  onRemove,
}: {
  imagePath: string;
  onOpen: () => void;
  onRemove: () => void;
}) {
  const assetUrl = useAssetUrl(imagePath);

  return (
    <div className="query-row">
      <div className="query-thumb-frame">
        {assetUrl ? (
          <img className="query-thumb" src={assetUrl} alt={basename(imagePath)} />
        ) : (
          <div className="thumb-fallback">图</div>
        )}
      </div>
      <div className="query-meta">
        <strong>{basename(imagePath)}</strong>
        <span>{imagePath}</span>
      </div>
      <div className="query-actions">
        <button className="icon-button" onClick={onOpen}>
          打开
        </button>
        <button className="icon-button" onClick={onRemove}>
          移除
        </button>
      </div>
    </div>
  );
}

function ResultImage({ path, alt }: { path: string; alt: string }) {
  const assetUrl = useAssetUrl(path);

  if (!assetUrl) {
    return <div className="result-fallback">无法加载预览</div>;
  }

  return <img src={assetUrl} alt={alt} />;
}

function QueryMatchThumbnail({ match }: { match: MatchRecord | null }) {
  const assetUrl = useAssetUrl(match?.query_image ?? "");
  const imageSize = useImageNaturalSize(assetUrl);

  if (!match || !assetUrl) {
    return <div className="result-fallback">暂无拼接图</div>;
  }

  if (!imageSize) {
    return (
      <div className="query-match-canvas">
        <img
          className="query-match-image query-match-image-loading"
          src={assetUrl}
          alt={basename(match.query_image)}
        />
      </div>
    );
  }

  const layout = buildContainLayout(
    imageSize.width,
    imageSize.height,
    QUERY_PREVIEW_WIDTH,
    QUERY_PREVIEW_HEIGHT
  );

  return (
    <div className="query-match-canvas">
      <img
        className="query-match-image"
        src={assetUrl}
        alt={basename(match.query_image)}
        style={{
          width: `${layout.renderedWidth}px`,
          height: `${layout.renderedHeight}px`,
          left: `${layout.offsetX}px`,
          top: `${layout.offsetY}px`,
        }}
      />
      <span
        className="query-match-focus"
        style={{
          left: `${layout.offsetX + (match.segment_rect.x / imageSize.width) * layout.renderedWidth}px`,
          top: `${layout.offsetY + (match.segment_rect.y / imageSize.height) * layout.renderedHeight}px`,
          width: `${Math.max(
            10,
            (match.segment_rect.width / imageSize.width) * layout.renderedWidth
          )}px`,
          height: `${Math.max(
            10,
            (match.segment_rect.height / imageSize.height) * layout.renderedHeight
          )}px`,
        }}
      />
    </div>
  );
}

export default function App() {
  const [settings, setSettings] = useState<SearchSettings>(() => loadSettings());
  const [logs, setLogs] = useState<string[]>([
    "欢迎使用 FindPic。请选择图片文件夹和待查图片。",
  ]);
  const [outcome, setOutcome] = useState<SearchOutcome | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState("");
  const [runSummary, setRunSummary] = useState<RunSummary>(idleSummary);

  useEffect(() => {
    const dispose = window.findpic.onLog((line) => {
      setLogs((current) => [line, ...current].slice(0, 120));
    });
    return dispose;
  }, []);

  useEffect(() => {
    saveSettings(settings);
  }, [settings]);

  function pushLog(line: string) {
    setLogs((current) => [line, ...current].slice(0, 120));
  }

  async function pickSourceFolder() {
    try {
      const selected = await window.findpic.pickSourceFolder();
      if (!selected) {
        return;
      }
      setSettings((current) => ({ ...current, sourceFolder: selected }));
      pushLog(`已选择图片文件夹：${selected}`);
      setError("");
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  }

  async function pickQueryImages() {
    try {
      const selected = await window.findpic.pickQueryImages();
      if (!selected.length) {
        return;
      }

      setSettings((current) => ({
        ...current,
        queryImages: Array.from(new Set([...current.queryImages, ...selected])),
      }));
      pushLog(`已添加 ${selected.length} 张待查图片。`);
      setError("");
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  }

  function removeQueryImage(target: string) {
    setSettings((current) => ({
      ...current,
      queryImages: current.queryImages.filter((item) => item !== target),
    }));
  }

  async function handleSearch() {
    if (!settings.sourceFolder) {
      setError("请先选择图片文件夹。");
      return;
    }

    if (!settings.queryImages.length) {
      setError("请至少添加一张待查图片。");
      return;
    }

    setRunning(true);
    setError("");
    setOutcome(null);
    setRunSummary({
      phase: "running",
      title: "正在搜索",
      detail: `正在检查图片文件夹，并处理 ${settings.queryImages.length} 张待查图片。`,
      sourceCount: 0,
      queryCount: settings.queryImages.length,
      segmentCount: 0,
      resultCount: 0,
    });
    pushLog("开始查找，请稍候...");

    try {
      const response = (await window.findpic.runSearch({
        sourceFolder: settings.sourceFolder,
        queryImages: settings.queryImages,
        recursive: settings.recursive,
        minScore: settings.minScore,
        maxResults: settings.maxResults,
      })) as SearchBridgeResponse;

      if (!response.success || !response.outcome) {
        const message = response.error || "搜索失败，请稍后重试。";
        setError(message);
        setRunSummary({
          phase: "error",
          title: "搜索失败",
          detail: message,
          sourceCount: 0,
          queryCount: settings.queryImages.length,
          segmentCount: 0,
          resultCount: 0,
        });
        pushLog(`搜索失败：${message}`);
        return;
      }

      const nextOutcome = response.outcome as SearchOutcome;
      const detail = `已检查 ${nextOutcome.index_summary.image_count} 张图片，识别 ${nextOutcome.report.segment_count} 个区域，找到 ${nextOutcome.report.results.length} 张相似图片。`;

      startTransition(() => {
        setOutcome(nextOutcome);
      });
      setRunSummary({
        phase: "success",
        title: nextOutcome.report.results.length > 0 ? "搜索完成" : "搜索完成，未找到相似图",
        detail,
        sourceCount: nextOutcome.index_summary.image_count,
        queryCount: nextOutcome.report.query_images.length,
        segmentCount: nextOutcome.report.segment_count,
        resultCount: nextOutcome.report.results.length,
      });
      pushLog(`搜索完成：${detail}`);
    } catch (reason) {
      const message = reason instanceof Error ? reason.message : String(reason);
      setError(message);
      setRunSummary({
        phase: "error",
        title: "搜索失败",
        detail: message,
        sourceCount: 0,
        queryCount: settings.queryImages.length,
        segmentCount: 0,
        resultCount: 0,
      });
      pushLog(`搜索失败：${message}`);
    } finally {
      setRunning(false);
    }
  }

  async function openPath(targetPath: string) {
    try {
      await window.findpic.openPath(targetPath);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  }

  const results = outcome?.report.results ?? [];
  const topResult = results[0] ?? null;
  const stats = {
    sourceCount: outcome?.index_summary.image_count ?? runSummary.sourceCount,
    queryCount: outcome?.report.query_images.length ?? runSummary.queryCount,
    segmentCount: outcome?.report.segment_count ?? runSummary.segmentCount,
    resultCount: results.length || runSummary.resultCount,
  };
  const resultsTip = outcome
    ? `本次已检查 ${outcome.index_summary.image_count} 张图片，找到 ${outcome.report.results.length} 张相似图片。`
    : running
      ? "正在处理图片，请稍候。"
      : "开始查找后，这里会显示找到的图片和打开入口。";

  return (
    <div className="app-shell">
      <div className="background-orb orb-left" />
      <div className="background-orb orb-right" />

      <section className="top-shell glass-card">
        <div className="top-shell-header">
          <div className="brand-block">
            <div className="brand-mark">FP</div>
            <div>
              <h1>FindPic</h1>
              <p>图片查找助手</p>
            </div>
          </div>

          <div className="top-intro">
            <p className="eyebrow">开始查找</p>
            <h2>先选择图片文件夹和待查图片</h2>
            <p className="hero-copy">
              上方填写查找条件，下方查看结果。你只需要选择图片文件夹、添加待查图片，再按需要调整查找范围。
            </p>
          </div>

          <div className="top-status-panel">
            <span className={`status-chip ${running ? "status-live" : ""}`}>
              {running ? "执行中" : "就绪"}
            </span>
            <p className="top-status-note">支持一次添加多张图片，适合连续查找。</p>
          </div>
        </div>

        <div className="control-grid">
          <section className="control-card control-source">
            <div className="section-title-row">
              <h2>图片文件夹</h2>
              <span className={`status-chip ${running ? "status-live" : ""}`}>
                {running ? "正在处理" : "等待输入"}
              </span>
            </div>
            <p className="section-tip">会自动读取文件夹中的图片，无需额外准备。</p>
            <div className="input-row">
              <input
                value={settings.sourceFolder}
                onChange={(event) =>
                  setSettings((current) => ({
                    ...current,
                    sourceFolder: event.target.value,
                  }))
                }
                placeholder="选择要查找的图片文件夹"
              />
              <button className="secondary-button" onClick={pickSourceFolder}>
                选择
              </button>
            </div>
            <label className="toggle-row">
              <input
                type="checkbox"
                checked={settings.recursive}
                onChange={(event) =>
                  setSettings((current) => ({
                    ...current,
                    recursive: event.target.checked,
                  }))
                }
              />
              <span>递归扫描子目录</span>
            </label>
            <div className="button-row wrap-row">
              <button
                className="ghost-button"
                disabled={!settings.sourceFolder}
                onClick={() => openPath(settings.sourceFolder)}
              >
                打开文件夹
              </button>
            </div>
          </section>

          <section className="control-card control-query">
            <div className="section-title-row">
              <h2>待查图片</h2>
              <span className="inline-number">{settings.queryImages.length}</span>
            </div>
            <p className="section-tip">已添加的图片会保留在这里，方便继续增删。</p>
            <div className="button-row wrap-row">
              <button className="secondary-button" onClick={pickQueryImages}>
                添加图片
              </button>
              <button
                className="ghost-button"
                onClick={() =>
                  setSettings((current) => ({
                    ...current,
                    queryImages: [],
                  }))
                }
              >
                清空
              </button>
              <button
                className="ghost-button"
                disabled={!settings.queryImages[0]}
                onClick={() => openPath(settings.queryImages[0] || "")}
              >
                打开第一张图片
              </button>
            </div>

            <div className="query-list">
              {settings.queryImages.length === 0 ? (
                <div className="empty-inline">还没有添加待查图片。</div>
              ) : (
                settings.queryImages.map((imagePath) => (
                  <QueryImagePreview
                    imagePath={imagePath}
                    key={imagePath}
                    onOpen={() => openPath(imagePath)}
                    onRemove={() => removeQueryImage(imagePath)}
                  />
                ))
              )}
            </div>
          </section>

          <section className="control-card control-params">
            <div className="section-title-row">
              <h2>查找设置</h2>
              <span className="inline-number">{settings.maxResults}</span>
            </div>
            <p className="section-tip">可以按需要调节查找范围和显示数量。</p>

            <label className="slider-group">
              <div className="slider-label">
                <span>相似度下限</span>
                <strong>{scoreLabel(settings.minScore)}</strong>
              </div>
              <input
                type="range"
                min={0.5}
                max={0.95}
                step={0.01}
                value={settings.minScore}
                onChange={(event) =>
                  setSettings((current) => ({
                    ...current,
                    minScore: Number(event.target.value),
                  }))
                }
              />
            </label>

            <label className="slider-group">
              <div className="slider-label">
                <span>显示结果数量</span>
                <strong>{settings.maxResults}</strong>
              </div>
              <input
                type="range"
                min={12}
                max={120}
                step={4}
                value={settings.maxResults}
                onChange={(event) =>
                  setSettings((current) => ({
                    ...current,
                    maxResults: Number(event.target.value),
                  }))
                }
              />
            </label>

            <button
              className="primary-button search-button"
              onClick={handleSearch}
              disabled={running}
            >
              {running ? "正在搜索..." : "开始搜索"}
            </button>
          </section>

          <section className={`control-card control-run run-card run-card-${runSummary.phase}`}>
            <div className="run-card-main">
              <div>
                <div className="run-phase-row">
                  <span className={`run-phase-chip run-phase-${runSummary.phase}`}>
                    {runSummary.phase === "idle"
                      ? "未开始"
                      : runSummary.phase === "running"
                        ? "执行中"
                        : runSummary.phase === "success"
                          ? "已完成"
                          : "失败"}
                  </span>
                  <h2>{runSummary.title}</h2>
                </div>
                <p className="run-detail">{error || runSummary.detail}</p>
              </div>
              <div className="quick-actions">
                <button
                  className="secondary-button"
                  disabled={!settings.sourceFolder}
                  onClick={() => openPath(settings.sourceFolder)}
                >
                  打开文件夹
                </button>
                <button
                  className="secondary-button"
                  disabled={!settings.queryImages[0]}
                  onClick={() => openPath(settings.queryImages[0] || "")}
                >
                  打开待查图片
                </button>
                <button
                  className="secondary-button"
                  disabled={!topResult}
                  onClick={() => openPath(topResult?.candidate_path || "")}
                >
                  打开最相近图片
                </button>
                <button
                  className="ghost-button"
                  disabled={!topResult}
                  onClick={() => openPath(topResult ? dirname(topResult.candidate_path) : "")}
                >
                  打开所在文件夹
                </button>
                {error ? (
                  <button className="ghost-button" onClick={() => setError("")}>
                    收起错误
                  </button>
                ) : null}
              </div>
            </div>
          </section>
        </div>
      </section>

      <main className="results-shell">
        <section className="glass-card results-card">
          <div className="results-topbar">
            <div>
              <p className="eyebrow">查找结果</p>
              <h2>找到的图片</h2>
              <p className="section-tip">{resultsTip}</p>
            </div>
            <div className="button-row wrap-row">
              <button
                className="ghost-button"
                disabled={!topResult}
                onClick={() => openPath(topResult?.candidate_path || "")}
              >
                打开最相近图片
              </button>
              <button
                className="ghost-button"
                disabled={!topResult}
                onClick={() => openPath(topResult ? dirname(topResult.candidate_path) : "")}
              >
                打开所在文件夹
              </button>
            </div>
          </div>

          <div className="summary-grid">
            <div className="summary-item">
              <span>已检查图片</span>
              <strong>{stats.sourceCount}</strong>
            </div>
            <div className="summary-item">
              <span>待查图片</span>
              <strong>{stats.queryCount}</strong>
            </div>
            <div className="summary-item">
              <span>识别区域</span>
              <strong>{stats.segmentCount}</strong>
            </div>
            <div className="summary-item">
              <span>相似图片</span>
              <strong>{stats.resultCount}</strong>
            </div>
          </div>

          {error ? (
            <div className="error-panel">
              <div className="error-panel-title">这次没有完成查找</div>
              <div className="error-panel-text">{error}</div>
              <div className="error-panel-hint">
                常见原因：文件夹里没有图片、选择了错误位置、图片格式不支持，或者图片已被移动。
              </div>
            </div>
          ) : null}

          {results.length === 0 ? (
            <div className="empty-state">
              <div className="empty-icon">检</div>
              <h3>{running ? "正在搜索中" : "还没有结果"}</h3>
              <p>
                {running
                  ? "正在处理图片，请稍候。"
                  : "上方完成设置后点击“开始搜索”，下方会显示找到的图片。"}
              </p>
            </div>
          ) : (
            <div className="results-grid">
              {results.map((result, index) => {
                const primaryMatch = pickPrimaryMatch(result.matches);

                return (
                  <article className="result-item" key={result.candidate_path}>
                    <div className="result-media-stack">
                      <div className="result-preview-card">
                        <div className="result-preview-label">匹配拼接图</div>
                        <div className="result-preview-frame result-preview-frame-query">
                          <QueryMatchThumbnail match={primaryMatch} />
                        </div>
                        <div
                          className="result-preview-caption"
                          title={primaryMatch?.query_image || ""}
                        >
                          {primaryMatch ? basename(primaryMatch.query_image) : "暂无对应拼接图"}
                        </div>
                      </div>

                      <div className="result-preview-card">
                        <div className="result-preview-label">对应原图</div>
                        <div className="result-preview-frame">
                          <ResultImage
                            path={result.candidate_path}
                            alt={result.candidate_relative_path}
                          />
                        </div>
                        <div
                          className="result-preview-caption"
                          title={result.candidate_relative_path}
                        >
                          {basename(result.candidate_relative_path)}
                        </div>
                      </div>
                    </div>

                    <div className="result-body">
                      <div className="result-head-row">
                        <div className="result-header">
                          <h3>{basename(result.candidate_relative_path)}</h3>
                          <p>{result.candidate_relative_path}</p>
                        </div>
                        <div className="result-rank">TOP {index + 1}</div>
                      </div>

                      {primaryMatch ? (
                        <div className="result-match-summary">
                          <span className="result-match-summary-label">当前对应</span>
                          <strong>
                            {basename(primaryMatch.query_image)} · {primaryMatch.segment_label}
                          </strong>
                        </div>
                      ) : null}

                      <div className="pill-row">
                        <span className="metric-pill accent">
                          相似度 {scoreLabel(result.best_score)}
                        </span>
                        <span className="metric-pill">匹配 {result.match_count} 处</span>
                        <span className="metric-pill">
                          综合分数 {result.total_score.toFixed(3)}
                        </span>
                      </div>

                      <div className="result-path-block">
                        <span className="result-path-label">文件位置</span>
                        <div className="result-path" title={result.candidate_path}>
                          {result.candidate_path}
                        </div>
                      </div>

                      <div className="match-list">
                        {result.matches.slice(0, 4).map((match, matchIndex) => (
                          <div
                            className="match-row"
                            key={`${result.candidate_path}-${matchIndex}-${match.segment_label}`}
                          >
                            <span>
                              {basename(match.query_image)} · {match.segment_label}
                            </span>
                            <strong>{scoreLabel(match.score)}</strong>
                          </div>
                        ))}
                      </div>
                    </div>

                    <div className="result-side">
                      <button
                        className="secondary-button"
                        onClick={() => openPath(result.candidate_path)}
                      >
                        打开图片
                      </button>
                      <button
                        className="ghost-button"
                        onClick={() => openPath(dirname(result.candidate_path))}
                      >
                        打开文件夹
                      </button>
                    </div>
                  </article>
                );
              })}
            </div>
          )}
        </section>

        <section className="glass-card logs-card">
          <div className="section-title-row">
            <div>
              <h2>处理记录</h2>
              <p className="section-tip">这里会显示最近的处理进度和结果。</p>
            </div>
            <button className="ghost-button" onClick={() => setLogs(["日志已清空。"])}>
              清空日志
            </button>
          </div>
          <div className="log-list">
            {logs.map((line, index) => (
              <div className="log-line" key={`${line}-${index}`}>
                {line}
              </div>
            ))}
          </div>
        </section>
      </main>
    </div>
  );
}
