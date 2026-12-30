window.sendCmd = function (type, payload) {
  const msg = payload !== undefined ? { type, payload } : { type };
  try {
    if (window.ipc && typeof window.ipc.postMessage === 'function') {
      window.ipc.postMessage(JSON.stringify(msg));
    }
  } catch (e) {
    console.error('IPC send failed:', e);
  }
};

window.__velaHandlers = [];
window.onBackendEvent = function (fn) {
  window.__velaHandlers.push(fn);
};

window.__velaReceive = function (ev) {
  for (const fn of window.__velaHandlers) {
    try {
      fn(ev);
    } catch (e) {
      console.error('IPC handler error:', e);
    }
  }
};

function pickContrastFg(r, g, b) {
  const toLinear = (c) => {
    const s = c / 255;
    return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  };
  const lum = 0.2126 * toLinear(r) + 0.7152 * toLinear(g) + 0.0722 * toLinear(b);
  const cWhite = 1.05 / (lum + 0.05);
  const cDark = (lum + 0.05) / 0.052;
  return cDark >= cWhite ? '#09090b' : '#ffffff';
}

window.__velaActivePack = null;
window.__velaCustomVarKeys = [];

window.applyTheme = function (theme, accent, cfg, activePack) {
  if (activePack !== undefined) {
    window.__velaActivePack = activePack || null;
  }
  const pack = window.__velaActivePack;
  const root = document.documentElement;
  const t = (pack && pack.base_theme) || theme || 'adaptive';
  root.setAttribute('data-theme', t);
  if (cfg) {
    const gStyle = (pack && pack.glass_style) || cfg.glass_style || 'live';
    root.setAttribute('data-glass', gStyle);
    root.setAttribute('data-motion', cfg.motion_style || 'springy');
    const speedMap = { relaxed: 1.38, normal: 1.0, snappy: 0.7 };
    root.style.setProperty('--motion-k', String(speedMap[cfg.motion_speed] || 1.0));
    const baseTint = (pack && typeof pack.glass_tint === 'number') ? pack.glass_tint : cfg.glass_tint;
    const tint = Math.max(0.3, Math.min(0.95, typeof baseTint === 'number' ? baseTint : 0.82));
    let effAlpha = tint;
    if (gStyle === 'solid') effAlpha = 1;
    else if (gStyle === 'clear') effAlpha = 0.42;
    else if (gStyle === 'live') effAlpha = Math.max(0.62, Math.min(0.88, tint * 0.92));
    root.style.setProperty('--glass-alpha', String(effAlpha));
  }
  if (accent && t === 'adaptive') {
    root.style.setProperty('--tint-r', accent.tint_r);
    root.style.setProperty('--tint-g', accent.tint_g);
    root.style.setProperty('--tint-b', accent.tint_b);
  } else {
    root.style.removeProperty('--tint-r');
    root.style.removeProperty('--tint-g');
    root.style.removeProperty('--tint-b');
  }
  let r = null, g = null, b = null;
  const custom = (pack && pack.accent_color ? pack.accent_color.trim() : '') || (cfg && cfg.accent_color ? cfg.accent_color.trim() : '');
  if (custom && /^#[0-9a-fA-F]{6}$/.test(custom)) {
    r = parseInt(custom.slice(1, 3), 16);
    g = parseInt(custom.slice(3, 5), 16);
    b = parseInt(custom.slice(5, 7), 16);
  } else if (accent && (t === 'adaptive' || custom === 'windows')) {
    r = accent.accent_r;
    g = accent.accent_g;
    b = accent.accent_b;
  }
  if (r !== null) {
    root.style.setProperty('--accent-r', r);
    root.style.setProperty('--accent-g', g);
    root.style.setProperty('--accent-b', b);
    root.style.setProperty('--surface-active', `rgb(${r}, ${g}, ${b})`);
    root.style.setProperty('--on-active', pickContrastFg(r, g, b));
  } else {
    root.style.removeProperty('--accent-r');
    root.style.removeProperty('--accent-g');
    root.style.removeProperty('--accent-b');
    root.style.removeProperty('--surface-active');
    root.style.removeProperty('--on-active');
  }

  // Clear previously injected custom theme CSS vars before applying the new pack.
  for (const k of window.__velaCustomVarKeys) {
    root.style.removeProperty(k);
  }
  window.__velaCustomVarKeys = [];
  if (pack && pack.vars && typeof pack.vars === 'object') {
    for (const [k, v] of Object.entries(pack.vars)) {
      if (k.startsWith('--') && typeof v === 'string') {
        root.style.setProperty(k, v);
        window.__velaCustomVarKeys.push(k);
      }
    }
  }

  // Inject ThemePack custom CSS + global user custom CSS.
  let styleEl = document.getElementById('vela-custom-theme-css');
  const combinedCss = `${(pack && pack.custom_css) || ''}\n${(cfg && cfg.custom_css) || ''}`.trim();
  if (combinedCss) {
    if (!styleEl) {
      styleEl = document.createElement('style');
      styleEl.id = 'vela-custom-theme-css';
      document.head.appendChild(styleEl);
    }
    styleEl.textContent = combinedCss;
  } else if (styleEl) {
    styleEl.textContent = '';
  }
};

window.spawnBloom = function (targetEl, clientX, clientY) {
  if (!targetEl) return;
  if (document.documentElement.getAttribute('data-motion') === 'calm') return;
  const rect = targetEl.getBoundingClientRect();
  const size = Math.max(rect.width, rect.height, 44);
  const pos = getComputedStyle(targetEl).position;
  if (pos === 'static') targetEl.style.position = 'relative';
  targetEl.style.overflow = 'hidden';
  const wave = document.createElement('span');
  wave.className = 'bloom-wave';
  wave.style.width = `${size}px`;
  wave.style.height = `${size}px`;
  wave.style.left = `${clientX - rect.left}px`;
  wave.style.top = `${clientY - rect.top}px`;
  targetEl.appendChild(wave);
  wave.addEventListener('animationend', () => wave.remove(), { once: true });
};

window.fmtSpeed = function (bps) {
  if (!bps || bps < 0) bps = 0;
  if (bps >= 1073741824) return (bps / 1073741824).toFixed(1) + 'G';
  if (bps >= 1048576) return (bps / 1048576).toFixed(1) + 'M';
  if (bps >= 1024) return Math.round(bps / 1024) + 'K';
  return Math.round(bps) + 'B';
};

window.fmtSpeedFull = function (bps) {
  if (!bps || bps < 0) bps = 0;
  if (bps >= 1073741824) return (bps / 1073741824).toFixed(2) + ' GB/s';
  if (bps >= 1048576) return (bps / 1048576).toFixed(1) + ' MB/s';
  if (bps >= 1024) return Math.round(bps / 1024) + ' KB/s';
  return Math.round(bps) + ' B/s';
};

window.fmtTime = function (secs) {
  secs = Math.max(0, Math.floor(secs || 0));
  const m = Math.floor(secs / 60);
  const s = secs % 60;
  return m + ':' + (s < 10 ? '0' + s : s);
};

window.escHtml = function (str) {
  return String(str || '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
};
