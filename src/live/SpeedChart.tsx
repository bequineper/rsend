import type { SpeedSample } from "./browser";

export function SpeedChart({ samples }: { samples?: SpeedSample[] }) {
  if (!samples || samples.length < 2) return null;

  const width = 560;
  const height = 96;
  const padX = 6;
  const padY = 10;

  const maxBps = Math.max(
    1,
    ...samples.map((s) => Math.max(s.instantBps, s.ewmaBps)),
  );
  const maxMbps = (maxBps * 8) / 1e6;

  const xFor = (idx: number) =>
    padX + (idx / (samples.length - 1)) * (width - padX * 2);
  const yFor = (bps: number) =>
    height - padY - (Math.max(0, bps) / maxBps) * (height - padY * 2);

  const instantPoints = samples
    .map((s, i) => `${xFor(i).toFixed(1)},${yFor(s.instantBps).toFixed(1)}`)
    .join(" ");
  const ewmaPoints = samples
    .map((s, i) => `${xFor(i).toFixed(1)},${yFor(s.ewmaBps).toFixed(1)}`)
    .join(" ");

  const areaPoints = `${xFor(0).toFixed(1)},${height - padY} ${ewmaPoints} ${xFor(samples.length - 1).toFixed(1)},${height - padY}`;
  const last = samples[samples.length - 1];

  return (
    <div className="rs-chart-box" aria-label="Gráfico de velocidade em tempo real">
      <div className="rs-chart-head">
        <span>Velocidade ao longo do tempo (EWMA verde-limão · instantânea tracejada)</span>
        <strong>
          Topo: {maxMbps.toLocaleString("pt-BR", { maximumFractionDigits: 1 })} Mbps ·{" "}
          {last.activeConnections} fluxo(s)
        </strong>
      </div>
      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="rs-chart-svg"
        role="img"
        aria-label={`Velocidade máxima observada no gráfico: ${maxMbps.toFixed(1)} Mbps`}
      >
        <line
          x1={padX}
          y1={height / 2}
          x2={width - padX}
          y2={height / 2}
          stroke="#252831"
          strokeDasharray="3 4"
        />
        <polygon points={areaPoints} fill="rgba(166, 230, 0, 0.10)" />
        <polyline
          fill="none"
          stroke="#6b7280"
          strokeWidth="1.2"
          strokeDasharray="3 3"
          points={instantPoints}
        />
        <polyline
          fill="none"
          stroke="#a6e600"
          strokeWidth="2"
          strokeLinejoin="round"
          strokeLinecap="round"
          points={ewmaPoints}
        />
      </svg>
    </div>
  );
}
