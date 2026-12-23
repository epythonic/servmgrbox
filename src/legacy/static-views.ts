import { icon } from "./icons";
import { escapeHtml } from "./format";

export function renderErrorView(error: string): string {
  return `<div class="error-state"><div class="error-icon">${icon("info")}</div><div><strong>servmgrbox couldn't complete that request</strong><p>${escapeHtml(error)}</p><button class="button button-quiet" data-action="retry">${icon("refresh")} Refresh this view</button></div></div>`;
}

export function renderInlineErrorView(error: string): string {
  return `<div class="inline-error">${icon("info")}<span>${escapeHtml(error)}</span><button data-action="dismiss-error">${icon("close")}</button></div>`;
}

export function renderUnsupportedView(title: string, copy: string): string {
  return `<div class="unsupported"><div class="unsupported-art">${icon("shield")}</div><div class="eyebrow">Capability not detected</div><h2>${escapeHtml(title)}</h2><p>${escapeHtml(copy)}</p><button class="button button-quiet" data-action="refresh">${icon("refresh")} Check again</button></div>`;
}
