// Layout only. Controls and surfaces inherit the sandbox's active Wealthfolio theme.
export const styles = `
.analytics {
  --price: var(--info, #5b3fc4);
  --average: var(--success, #357941);
  --simple: var(--warning, #8a5a12);
  --quiet: var(--muted-foreground, #666);
  margin-inline: auto;
  max-width: 62rem;
  padding: 1rem 1rem 2rem;
  font-size: .875rem;
  font-variant-numeric: tabular-nums;
  line-height: 1.48;
}
.analytics, .analytics .stack, .analytics .split, .analytics .block {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  align-content: start;
  gap: .875rem;
}
.analytics .split { gap: 1.25rem }
.analytics .block { padding: 1rem; gap: .75rem }
.analytics .listing { overflow: hidden }
.analytics header, .analytics .between, .analytics .pair, .analytics .choices,
.analytics .headline { display: flex; align-items: center; gap: .625rem }
.analytics header { min-height: 2.75rem }
.analytics header button { margin-inline-start: -.625rem }
.analytics header h1 { flex: 1; min-width: 0 }
.analytics header svg.forward { width: 1.25rem; height: 1.25rem }
.analytics .between { justify-content: space-between; flex-wrap: wrap }
.analytics h1, .analytics h2, .analytics p { margin: 0 }
.analytics h1 { font-size: 1.375rem; font-weight: 680; line-height: 1.18; letter-spacing: -.025em }
.analytics h2 { font-size: 1.0625rem; font-weight: 630; line-height: 1.28; letter-spacing: -.015em }
.analytics strong { font-weight: 630 }
.analytics .sub, .analytics .note, .analytics .code, .analytics .copy > span,
.analytics .unavailable, .analytics .pending { color: var(--quiet) }
.analytics .sub { font-size: .8125rem }
.analytics header + .sub { margin-top: -.5rem }
.analytics .note, .analytics .copy > span { font-size: .78rem }
.analytics .code { font-size: .7rem; white-space: nowrap; letter-spacing: .02em }
.analytics .big { font-size: 1.75rem; font-weight: 650; letter-spacing: -.03em; line-height: 1.18 }
.analytics .headline { font-size: 1.25rem; font-weight: 640; letter-spacing: -.02em; flex-wrap: wrap }
.analytics .price { color: var(--price) }
.analytics .average { color: var(--average) }
.analytics .simple { color: var(--simple) }
.analytics .gain { color: var(--success) }
.analytics .loss, .analytics [role=alert] { color: var(--destructive) }
.analytics .plot { width: 100%; aspect-ratio: auto; height: 10.5rem; min-width: 0 }
.analytics .plot.compact { height: 7.25rem }
.analytics .legend button { padding-inline: .75rem }
.analytics .action { width: 100%; min-height: 2.875rem; height: auto; white-space: normal; gap: .625rem }
.analytics .action > .forward { margin-inline-start: auto }
.analytics:dir(rtl) .forward { transform: rotate(180deg) }
.analytics .item {
  width: 100%;
  min-height: 3.75rem;
  height: auto;
  justify-content: flex-start;
  white-space: normal;
  text-align: start;
  border-radius: 0;
  gap: .625rem;
  padding: .75rem .875rem;
  vertical-align: middle;
  outline-offset: -3px;
}
.analytics .item + .item { border-top-color: var(--border) }
.analytics .item[aria-current] { background: var(--muted) }
.analytics .copy { flex: 1; min-width: 0; display: grid; gap: .15rem; line-height: 1.33 }
.analytics .copy > span { font-weight: 420 }
.analytics .symbol {
  display: inline-flex; align-items: center; justify-content: center;
  width: 2.25rem; height: 2.25rem; flex-shrink: 0;
  background: var(--info-subtle); color: var(--info-subtle-foreground);
  border-radius: var(--control-radius, .75rem);
}
.analytics .symbol.gain { color: var(--success-subtle-foreground); background: var(--success-subtle) }
.analytics .symbol.loss { color: var(--destructive-subtle-foreground); background: var(--destructive-subtle) }
.analytics .symbol svg { width: 1.125rem; height: 1.125rem }
.analytics .disabled-tools .symbol { background: var(--muted); color: var(--quiet) }
.analytics .disabled-tools .item { min-height: 3.25rem; padding-block: .5rem }
.analytics .choices { gap: .375rem; flex-wrap: wrap }
.analytics .choices button { flex: 1 1 auto; min-height: 2.75rem; padding-inline: .5rem }
.analytics .market { display: grid; align-items: start; grid-template-columns: repeat(2, minmax(0,1fr)); gap: .625rem }
.analytics .tile {
  display: grid; gap: .75rem; grid-template-columns: minmax(0,1fr); height: auto;
  padding: 1rem; white-space: normal; text-align: start; border-radius: var(--card-radius);
}
.analytics .tile.gain { color: var(--success-subtle-foreground); background: var(--success-subtle) }
.analytics .tile.loss { color: var(--destructive-subtle-foreground); background: var(--destructive-subtle) }
.analytics .tile[aria-pressed=true] { border-color: currentColor }
.analytics .tile:hover { box-shadow: inset 0 0 0 1px currentColor }
.analytics .tile > span:last-child { font-size: .75rem }
.analytics td, .analytics th { height: auto; padding: .55rem .25rem; text-align: end; font-size: .8125rem }
.analytics td:first-child, .analytics th:first-child { text-align: start }
.analytics .board td, .analytics .board th { text-align: center; width: 33.333% }
.analytics .board button { width: 100%; min-height: 2.75rem; padding-inline: .25rem }
@media (min-width: 42rem) {
  .analytics { padding-inline: 1.5rem }
  .analytics .split { grid-template-columns: repeat(2, minmax(0,1fr)); align-items: start }
  .analytics .plot.compact { height: 10rem }
}
@media (min-width: 42rem) and (max-height: 28rem) {
  .analytics { padding-block-start: .4rem; gap: .55rem }
  .analytics .block { padding: .8rem; gap: .55rem }
  .analytics td, .analytics th { padding-block: .4rem }
  .analytics .plot { height: 8.5rem }
}
@media (max-width: 22rem) {
  .analytics { padding-inline: .625rem }
  .analytics .block, .analytics .tile { padding: .75rem }
  .analytics .item { padding-inline: .625rem; gap: .5rem }
  .analytics h1 { font-size: 1.175rem }
  .analytics .big { font-size: 1.45rem }
  .analytics .code { display: none }
}
`;
