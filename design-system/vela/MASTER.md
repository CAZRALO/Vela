# Vela Design System (MASTER)

Visual direction fusing **Smooth**'s wallpaper-adaptive glass surfaces & thick pill controls, **inTip**'s OLED-clean top dynamic notch & dock hover magnification, and **TrafficMonitor**'s dense tabular hardware telemetry.

## Themes

| Token | `adaptive` (default) | `smooth-dark` | `intip-black` | `frosted-light` |
|---|---|---|---|---|
| `--glass-bg` | `rgba(var(--tint-r), var(--tint-g), var(--tint-b), 0.78)` | `rgba(24, 24, 42, 0.80)` | `rgba(10, 10, 12, 0.90)` | `rgba(245, 246, 250, 0.84)` |
| `--surface-elevated` | `rgba(255, 255, 255, 0.08)` | `rgba(139, 130, 246, 0.14)` | `rgba(255, 255, 255, 0.07)` | `rgba(15, 23, 42, 0.06)` |
| `--surface-active` | `#a78bfa` (adaptive accent) | `#a78bfa` | `#f5f5f7` | `#4f46e5` |
| `--text-primary` | `#f8fafc` | `#f8fafc` | `#ffffff` | `#0f172a` |
| `--text-secondary` | `rgba(248, 250, 252, 0.72)` | `rgba(226, 232, 240, 0.72)` | `rgba(255, 255, 255, 0.68)` | `rgba(15, 23, 42, 0.70)` |
| `--border-glass` | `rgba(255, 255, 255, 0.14)` | `rgba(196, 181, 253, 0.18)` | `rgba(255, 255, 255, 0.10)` | `rgba(15, 23, 42, 0.12)` |
| `--accent` | `rgb(var(--accent-r), var(--accent-g), var(--accent-b))` | `#a78bfa` | `#c4b5fd` | `#6366f1` |

## Typography
- UI font stack: `"Segoe UI Variable Text", "Segoe UI", "Inter", system-ui, sans-serif`
- Numeric telemetry & clocks: `font-variant-numeric: tabular-nums;`
- Minimum contrast: `>= 4.5:1` for primary and secondary text across all themes.

## Shape & Motion
- Outer glass radii: Notch `0 0 22px 22px`, Dock pill `22px`, Flyout panel `24px`, Control tiles `16px`, Pill sliders `16px`.
- Icons: Consistent 1.75px stroke SVG icons (no emojis for UI chrome).
- Motion: `160-240ms cubic-bezier(0.22, 1, 0.36, 1)` for panels; `requestAnimationFrame` Gaussian magnification for dock icons.
- Respects `@media (prefers-reduced-motion: reduce)`.