// Offline artwork source. Run node scripts/ui/brand/bamboo.mjs with Python fontTools installed.
// The desktop and Android clients embed identical clips. No JS runtime is needed in the app.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { execFileSync } from 'node:child_process'
import { gunzipSync, gzipSync } from 'node:zlib'
import { fileURLToPath } from 'node:url'

const output = new URL('../../../crates/ui-home/assets/brand/', import.meta.url)
const glyphs = fileURLToPath(new URL('glyphs.py', import.meta.url))
const type = JSON.parse(execFileSync('python3', ['-B', glyphs]))
const svg = (w, h, body, s = 1) =>
  '<svg xmlns="http://www.w3.org/2000/svg" width="' +
  Math.round(w * s) +
  '" height="' +
  Math.round(h * s) +
  '" viewBox="0 0 ' +
  w +
  ' ' +
  h +
  '">' +
  body +
  '</svg>'
const path = (d, c, attr = '') => '<path d="' + d + '" fill="' + c + '" ' + attr + '/>'
const rect = (x, y, w, h, c, r = 0) =>
  '<rect x="' +
  x +
  '" y="' +
  y +
  '" width="' +
  w +
  '" height="' +
  h +
  '" rx="' +
  r +
  '" fill="' +
  c +
  '"/>'
const dot = (x, y, r, c) =>
  '<circle cx="' + x + '" cy="' + y + '" r="' + r + '" fill="' + c + '"/>'
const group = (x, y, k, b, attr = '') =>
  '<g transform="translate(' + x + ' ' + y + ') scale(' + k + ')" ' + attr + '>' + b + '</g>'
const line = (d, c, w) =>
  path(d, 'none', 'stroke="' + c + '" stroke-width="' + w + '" stroke-linecap="round"')
function word(str, x, y, sz, c, spacing = -1, weight = 'SemiBold', stroke = 0) {
  let t = ''
  for (let ch of str) {
    const [w, d] = type[weight][ch]
    const attr = stroke
      ? 'stroke="' + c + '" stroke-width="' + stroke + '" stroke-linejoin="round"'
      : ''
    t +=
      '<g transform="translate(' +
      x +
      ' ' +
      y +
      ') scale(' +
      sz / 1000 +
      ' ' +
      -sz / 1000 +
      ')">' +
      path(d, c, attr) +
      '</g>'
    x += (w * sz) / 1000 + spacing
  }
  return [t, x - spacing]
}

const white = '#FFFFFF',
  snow = '#F8FFFE',
  ice = '#94D4E4',
  frost = '#CCEFFF',
  gold = '#FFBD32'
const dark = '#073A2E',
  leaf = '#0B9668',
  shoot = '#30BD76',
  lime = '#9BE447'
const orange = '#FF8D20',
  plum = '#432750',
  red = '#E73548',
  wine = '#AE1836'
const palettes = [
  {
    ink: '#122825',
    minor: '#374D47',
  },
  {
    ink: '#F2FCF7',
    minor: '#C9D9D4',
  },
]
function sprig() {
  return (
    path('M0 0V-8H-6V-14H-12V-26H-4V-22H3V-16H8V-2Z', leaf) +
    path('M-12-26H-1V-22H5V-16H8V-10H3V-16H-4V-20H-12Z', lime) +
    path('M7-3V-15H13V-22H22V-26H39V-19H34V-13H26V-8H17V-3Z', shoot) +
    path('M7-3L39-26V-19H34V-13H26V-8H17V-3Z', leaf)
  )
}
function hat() {
  return (
    path('M0 28L5 15H11V9H18V4H35V8H41V16H49V24H54V30Z', red) +
    path('M5 15H11V9H18V4H28L14 27H4ZM37 16H44V24H49V28H40Z', wine) +
    path('M16 23H53V28H58V36H52V39H11V35H8V27H16Z', ice) +
    path('M11 24H54V28H58V34H12V30H8V26H11Z', white) +
    rect(-5, 20, 13, 13, ice, 4) +
    rect(-5, 20, 12, 10, snow, 4)
  )
}
function witch() {
  return (
    path('M7 39L13 28H18L26 8L45 2L39 10L33 12L39 28H47L55 37Z', plum) +
    path('M14 29L26 8L45 2L32 12L26 29Z', '#72489B') +
    path('M15 23H37L39 29H12Z', orange) +
    rect(21, 22, 8, 7, gold) +
    path('M2 30H48L56 36L1 39Z', '#281D35')
  )
}
function star(x, y, k, c) {
  return group(x, y, k, path('M-2-7H2V-2H7V2H2V7H-2V2H-7V-2H-2Z', c))
}
function bambooB(night, holiday) {
  const rim = night ? '#88E5BD' : '#0D6C49'
  const main = night ? '#4ECF97' : '#008762'
  const face =
    'M0 0H38V4H44V10H49V25H44V30H39V32H46V37H51V54H46V60H41V64H0Z' +
    'M15 12V26H30V23H34V15H30V12ZM15 37V52H32V49H36V40H32V37Z'
  const b =
    path(
      'M0 0L7-5H44L50-1L55 5V20L49 26L57 33V50L46 60H7Z' +
        'M17 13V26H30V23H34V15H30V13ZM17 38V52H32V49H36V40H32V38Z',
      '#005740',
      'fill-rule="evenodd"',
    ) +
    path('M0 0L7-5H44L50-1L44 4H38V0Z', lime) +
    path('M40 32L49 26L55 31L46 37Z', '#37B879') +
    path(face, main, 'fill-rule="evenodd"') +
    path('M0 0H14V64H0Z', night ? '#8ADD57' : '#4EBB52') +
    path('M0 0L7-5H21L14 0ZM0 0H5V64H0Z', lime) +
    path('M-2 27H15V34H-2ZM-2 55H15V61H-2Z', rim) +
    path('M-2 26H15V29H-2ZM-2 54H15V57H-2Z', '#B1E855') +
    path('M15 12H30V15H21V26H15ZM15 37H32V40H21V52H15Z', dark)
  let deco = group(11, -1, 0.77, sprig())
  if (holiday === 'snow') deco = group(-10, -28, 0.94, hat(), 'transform-origin="0 0"')
  if (holiday === 'spooky') deco = group(-3, -28, 0.998, witch())
  return b + deco
}
function lantern() {
  return (
    path('M19 5V-3L24-8H30V-3H26V6Z', '#578443') +
    path('M8 4H36V8H41V13H45V32H41V38H36V42H8V38H3V32H0V13H4V8H8Z', '#E65718') +
    path('M12 3H31V8H36V15H39V30H34V37H28V42H16V37H10V30H6V15H10V8H12Z', orange) +
    path(
      'M6 13H11L18 20V23H8ZM37 13H33L26 20V23H35ZM8 27H15V31H19V27H27V31H31V27H37L30 36H15Z',
      plum,
    )
  )
}
function culm(x, y, h, w = 9) {
  let stem = rect(0, 0, w, h, leaf) + rect(0, 0, w * 0.46, h, shoot) + rect(0, 0, w, 3, lime)
  for (let j = 13; j < h - 3; j += 15)
    stem += rect(-1, j, w + 2, 4, '#005F45') + rect(-1, j - 1, w + 2, 2, lime)
  return group(x, y, 1, stem)
}
function smallLeaf(x, y, k = 1) {
  return group(
    x,
    y,
    k,
    path('M0 0V-6H5V-11H13V-14H25V-9H20V-4H10V0Z', shoot) +
      path('M0 0L25-14V-9H20V-4H10V0Z', '#008958'),
  )
}
// Independent artwork built on the same glyph outlines as the approved stem mark.

const charcoal = '#112825',
  fir = '#233F3B',
  mint = '#DCF1E8',
  tea = '#89B2A0',
  rose = '#FF9580'
const outline = (d, fill, col, width) =>
  path(d, fill, 'stroke="' + col + '" stroke-width="' + width + '" stroke-linejoin="round"')
const rotate = (deg, x, y, body) =>
  '<g transform="rotate(' + deg + ' ' + x + ' ' + y + ')">' + body + '</g>'
const flip = (dir, body) => '<g transform="scale(' + dir + ' 1)">' + body + '</g>'
const between = (x, a, b) => Math.min(1, Math.max(0, (x - a) / (b - a)))
function ease(x, a, b) {
  const t = between(x, a, b)
  return t * t * (3 - 2 * t)
}
function key(t, pairs) {
  for (let j = 1; j < pairs.length; j++) {
    if (t <= pairs[j][0]) {
      const [a, y] = pairs[j - 1],
        [b, z] = pairs[j]
      return y + (z - y) * ease(t, a, b)
    }
  }
  return pairs[pairs.length - 1][1]
}
function ear(night, w) {
  return rotate(
    w,
    -19,
    -32,
    outline(
      'M-30 -31V-40H-26V-44H-16V-41H-13V-31L-24-26H-27V-31Z',
      charcoal,
      night ? '#77A493' : charcoal,
      night ? 1.35 : 1,
    ) + path('M-28-33V-39H-25V-41H-20V-38H-23V-33Z', '#41605A'),
  )
}
function pandaEye(dir, look, blink, smile) {
  const d = 'M-20-13V-20H-17V-23H-10V-21H-7V-15H-10V-12H-18V-13Z'
  const cx = -13.25 + look * dir
  const open = 1 - blink
  const iris =
    dot(cx, -17.4, 3.9, '#091C1B') +
    rect(cx - 1.8 * dir - 1.2, -20, 2.8, 2.8, white, 0.6) +
    rect(cx + 1.35 * dir - 0.6, -16, 1.6, 1.5, '#B8D7D4', 0.2)
  const wink =
    blink > 1.4
      ? line('M-16-18L-14-16H-12L-10-18', mint, 1.55)
      : smile
        ? line('M-16-16L-14-18H-12L-10-16', snow, 1.65)
        : line('M-16-17H-10', mint, 1.6)
  return flip(
    dir,
    path(d, charcoal) +
      (open < 0.24
        ? wink
        : '<g transform="translate(0 -17) scale(1 ' +
          open +
          ') translate(0 17)">' +
          iris +
          '</g>') +
      rect(-22, -12, 6.6, 2.9, rose, 0.9),
  )
}
function pandaHead(night, event, t, look, tilt, blink, smile) {
  const stroke = night ? '#688C82' : '#6B9585'
  const twitch = key(t, [
    [0, 0],
    [0.78, 0],
    [0.92, -19],
    [1.09, 0],
    [2.1, 0],
    [2.23, -14],
    [2.4, 0],
  ])
  let s = ear(night, twitch) + flip(-1, ear(night, twitch * 0.45))
  s += outline(
    'M-27-12V-27H-24V-32H-18V-36H-12V-38H12V-36H18V-32H24V-27H27' +
      'V-12H24V-7H19V-4H13V-2H-13V-4H-19V-7H-24V-12Z',
    mint,
    stroke,
    1.3,
  )
  s += path(
    'M-25-14V-26H-22V-31H-17V-34H-10V-37H11V-34H17V-31H21V-26H24V-14' +
      'H21V-10H15V-7H9V-6H-12V-7H-18V-10H-22V-14Z',
    '#FFFEF8',
  )
  s += path('M-19-32H-14V-35H8V-34H13V-31H-14V-29H-19Z', white)
  const muzzle = group(
    look * 0.8,
    0,
    1,
    pandaEye(1, look * 0.65, blink, smile) +
      pandaEye(-1, look * 0.65, blink, smile) +
      path('M-3.3 -15H3.3V-12.5H1.5V-11.2H-1.5V-12.5H-3.3Z', charcoal) +
      (smile
        ? path('M-3.4-10H3.4V-7H2V-5H-2V-7H-3.4Z', charcoal) + rect(-2, -7.5, 4, 2.7, rose, 1)
        : line('M-3.8-9H-1.7L0-10.5L1.7-9H3.8', charcoal, 1.45)),
  )
  s += muzzle
  const bob = 5 * Math.sin(t * 5) - tilt * 0.6
  if (event === 'snow') {
    s += rotate(bob, 0, -37, group(-5, -58, 0.49, hat()))
  } else if (event === 'spooky') {
    s += rotate(bob, 0, -37, group(-12, -53, 0.4, lantern()))
  } else {
    s += rotate(bob, 0, -37, group(-4, -36, 0.46, sprig()))
  }
  return rotate(tilt, 0, -14, s)
}
function paw(night, dir, wave, press, phase) {
  const shape = 'M-6-6H-4V-8H4V-6H7V1H5V4H-4V3H-7V-4H-6Z'
  let ink = outline(shape, charcoal, night ? '#67998B' : charcoal, 1)
  ink += path('M-5-4H-3V-6H2V-4H-1V-3H-5Z', fir)
  if (wave > 0.28) {
    ink +=
      rect(-3, -2, 6, 4, '#F6B3A4', 1.5) +
      dot(-3.6, -3.5, 1.1, rose) +
      dot(-0.3, -5, 1.1, rose) +
      dot(3.1, -3.6, 1.1, rose)
  } else {
    ink +=
      rect(-4, 1, 1.5, 2, '#779B8F', 0.5) +
      rect(-0.7, 1, 1.5, 2, '#779B8F', 0.5) +
      rect(2.7, 1, 1.5, 1.9, '#779B8F', 0.5)
  }
  const x = dir * (23 + wave * (11 + 3 * Math.sin(phase)))
  const y = 44 - wave * (15 + 2 * Math.cos(phase)) + press
  const swing = wave * (-3 + 33 * Math.sin(phase))
  let arm = ''
  if (wave > 0.07) {
    arm = line('M' + dir * 22 + ' 43L' + x + ' ' + (y + 1), charcoal, 9)
  }
  return arm + group(x, y, 1, rotate(dir * 8 + swing, 0, 0, ink))
}
function glint(t, x, y, k, col, at) {
  const f = between(t, at, at + 0.43)
  const q = Math.sin(f * Math.PI) * k
  if (q < 0.01) return ''
  return star(x, y - 6 * f, q, col)
}
const clipHead =
  '<defs><clipPath id="rise-mask"><path d="M200 -31H368V45H300L280 52L256 45H200Z"/>' +
  '</clipPath></defs>'
function mascot(t, night, event) {
  const pop = key(t, [
    [0, 0],
    [0.32, 0],
    [0.64, 0.38],
    [0.76, 0.37],
    [1.1, 1.08],
    [1.29, 0.965],
    [1.5, 1],
    [3.55, 1],
    [3.73, 1.055],
    [4.07, 0.24],
    [4.2, 0.29],
    [4.52, 0],
  ])
  const grip = (at) =>
    key(t, [
      [0, 0],
      [at, 0],
      [at + 0.14, 1],
      [4.01 + at * 0.4, 1],
      [4.31 + at * 0.4, 0],
    ])
  const tilt = key(t, [
    [0, 0],
    [0.62, 7],
    [1.12, -4],
    [1.47, 0],
    [1.71, 0],
    [2.03, -9],
    [2.24, -9],
    [2.48, 6],
    [2.73, 4],
    [3.18, 6],
    [3.43, 0],
    [3.65, 0],
    [4.04, 11],
    [4.32, 0],
  ])
  const look = key(t, [
    [0, 0],
    [1.5, 0],
    [1.69, -1.65],
    [2.04, -1.65],
    [2.24, 0.42],
    [2.5, 0],
  ])
  let blink = 0
  for (const at of [1.38, 2.99, 3.35, 3.9]) {
    blink = Math.max(
      blink,
      key(t, [
        [at - 0.11, 0],
        [at - 0.03, 1],
        [at + 0.032, 1],
        [at + 0.109, 0],
      ]),
    )
  }
  const smile = t > 2.38 && t < 3.26
  const wave = key(t, [
    [0, 0],
    [2.2, 0],
    [2.43, 1],
    [3.047, 1],
    [3.34, 0],
  ])
  const phase = (t - 2.4) * Math.PI * 5.9
  const dy = 103 - 62 * pop + Math.sin(t * 5) * 0.62
  const shadow = group(
    280.8 + look,
    dy,
    1,
    path('M-23-4H23V18H-23Z', charcoal) + path('M-12-6H12V14H-12Z', mint),
  )
  const head = group(
    280.8 + look * 1.7,
    dy,
    1.05,
    pandaHead(night, event, t, look, tilt, blink, smile),
  )
  const back =
    pop === 0 ? '' : clipHead + '<g clip-path="url(#rise-mask)">' + shadow + head + '</g>'
  let fore = ''
  for (const side of [-1, 1]) {
    const f = grip(side === 1 ? 0.43 : 0.22)
    if (f < 0.01) continue
    const pawArt = paw(night, side, side === -1 ? 0 : wave, Math.sin(t * 4) * 0.52, phase)
    fore +=
      '<g transform="translate(280.8 43) scale(1 ' +
      f +
      ') translate(0 -43)">' +
      pawArt +
      '</g>'
  }
  fore +=
    glint(t, 316, 13, 0.78, gold, 2.39) +
    glint(t, 325, 24, 0.5, shoot, 2.62) +
    glint(t, 315, 14, 0.53, night ? lime : leaf, 2.92)
  return { back, fore, pop }
}
function celebration(night, event, t, pop) {
  if (event === 'snow') {
    let cable = line('M194 26Q235 57 306 23', '#338863', 3)
    let i = 0
    for (const [x, y, tint] of [
      [207, 34, red],
      [229, 40, gold],
      [253, 40, '#219FC7'],
      [278, 34, red],
      [300, 26, leaf],
    ]) {
      const f = Math.max(0, Math.sin((t * 10 * Math.PI) / 5.08 + i++))
      cable +=
        rect(x - 3.5, y, 7, 9, tint, 2) +
        rect(x - 2, y + 1, 3, 3, white, 1).replace('/>', ' opacity="' + f + '"/>')
    }
    return cable
  }
  if (event === 'spooky') {
    const fly = key(t, [
      [0, 0],
      [0.22, 0],
      [0.8, 1],
      [4.0, 1],
      [4.57, 0],
    ])
    const bat = path(
      'M0 9L5 5H17L24 10V4L30 9H36L42 4V10L49 5H61L66 9L56 13V19H45L33 27L21 19H10V13Z',
      night ? '#BD9BEB' : plum,
    )
    const flap = 1 - 0.46 * fly * (0.7 + 0.3 * Math.sin(t * 25))
    return (
      group(
        223 - fly * 87,
        3 + fly * (3 + Math.sin(t * 6) * 3),
        1 - 0.33 * fly,
        '<g transform="scale(1 ' + flap + ')">' + bat + '</g>',
      ) + star(307 + fly * 16, 24 - 8 * fly, 0.8, orange)
    )
  }
  return ''
}
function living(t, night, event) {
  const { back, fore, pop } = mascot(t, night, event)
  return celebration(night, event, t, pop) + back + baseWord(night, event) + fore
}
// At rest the wordmark stays completely unchanged. Each gesture owns its own prop rig.
function host(t, night, x, props = {}) {
  const jump = key(t, [
    [0, 0],
    [0.15, 0],
    [0.57, 0.91],
    [0.76, 1.06],
    [0.94, 0.99],
    [1.11, 1],
    [4.12, 1],
    [4.3, 1.03],
    [4.85, 0],
  ])
  const gaze = props.gaze || 0
  const dip = props.dip || 0
  const tilt = props.tilt || 0
  const shut = props.shut ?? blinkAt(t, 1.07, 3.7)
  const y = 36 + (1 - jump) * 60 + 0.7 * sin(t * 4) + dip
  let panda =
    outline('M-24 28V5H-20V-6H20V6H24V28Z', charcoal, night ? tea : charcoal, 1) +
    path('M-16-4H16V22H-16Z', mint) +
    group(gaze, 0, 0.925, pandaHead(night, 'base', t, gaze, tilt, shut, !!props.grin))
  const back = mask('ledge', x - 62, 124, 49, group(x, y, 1, panda))
  const ledge = baseWord(night)
  const visible = ease(jump, 0.59, 0.98)
  return { x, y, jump, visible, back, ledge }
}
function chunks(x, y, t, t0, col) {
  let bits = ''
  for (let j = 0; j < 6; j++) {
    const f = between(t, t0 + 0.021 * j, t0 + 0.42 + 0.02 * j)
    const k = (j % 2 ? -1 : 1) * (8 + j * 2.8)
    if (f > 0 && f < 1) {
      bits += alpha(
        1 - f ** 2,
        rect(
          x + f * k,
          y - f * (17 + (j % 3) * 18) + f * f * 53,
          2 + (j % 2),
          2 + (j % 2),
          j % 2 ? col : lime,
          0.4,
        ),
      )
    }
  }
  return bits
}
function snack(t, n) {
  const bites = [1.56, 2.31, 3.03, 3.78]
  const chomp = Math.max(...bites.map((a) => at(t, a, 0.14)))
  const crunch = Math.max(...bites.map((a) => at(t, a + 0.19, 0.15)))
  const lean = ease(t, 0.87, 1.28) * (1 - ease(t, 3.9, 4.2))
  const g = host(t, n, 278, {
    gaze: -1.3 * lean,
    tilt: -7 * lean + 5 * chomp,
    grin: chomp > 0.51,
    dip: chomp * 2 - 1.4 * crunch,
    shut: Math.max(blinkAt(t, 0.95, 4.15), chomp * 0.98),
  })
  const biteCount = bites.filter((a) => a < t).length
  const stalk = group(
    255,
    42,
    1,
    rotate(
      23 + 21 * lean + chomp * 3,
      0,
      0,
      group(
        0,
        1.1 * biteCount,
        1,
        culm(-4, -26, 30 - biteCount, 8) +
          (biteCount === 0 ? smallLeaf(1, -21, 0.41) : '') +
          (biteCount < 3 ? flip(-1, smallLeaf(2, -12, 0.53)) : '') +
          (biteCount > 0 ? rect(-3, -28, 3, 3, lime) : ''),
      ),
    ),
  )
  const arm =
    mitten(255 + 7 * lean, 41 - 5 * lean + chomp * 2, 0.94, 13, n) +
    mitten(291, 44, 0.91, -14, n)
  let flakes = ''
  for (const b of bites) flakes += chunks(273, 25, t, b, shoot)
  return (
    g.back +
    g.ledge +
    alpha(g.visible, stalk + arm + flakes) +
    glint(t, 311, 8, 0.74, gold, 3.84)
  )
}
function wings(t, n) {
  const open = 0.27 + 0.73 * Math.abs(sin(t * 15))
  const single = (dir) =>
    flip(
      dir,
      '<g transform="scale(' +
        open +
        ' 1)">' +
        outline('M1-2V-7H5V-10H11V-4H9V0H6V2H9V6H4V4H1Z', '#FEAE2A', '#C56522', 0.95) +
        rect(5, -7, 4, 4, '#FFF584') +
        rect(3, 1, 3, 3, '#FF784C') +
        '</g>',
    )
  return single(1) + single(-1) + rect(-1, -5, 2, 9, n ? mint : charcoal, 1)
}
function butterfly(t, n) {
  const x = key(t, [
    [0, 53],
    [0.64, 105],
    [1.18, 166],
    [1.6, 217],
    [2.17, 289],
    [2.67, 319],
    [3.34, 283],
    [3.72, 283],
    [4.25, 226],
    [4.94, 57],
  ])
  const y =
    key(t, [
      [0, 26],
      [0.54, 10],
      [1.15, 27],
      [1.66, 7],
      [2.25, -6],
      [2.64, 16],
      [3.35, 3],
      [3.73, 2],
      [4.16, -5],
      [4.94, 24],
    ]) +
    sin(t * 13) * 2
  const tilt = key(t, [
    [0, -4],
    [1.68, -12],
    [2.08, 3],
    [2.62, 12],
    [3.16, -3],
    [3.84, 0],
    [4.24, -12],
    [4.9, -4],
  ])
  const recoil = pivot(t, 3.27, 3.74)
  const reach = pivot(t, 2.2, 3.14)
  const g = host(t, n, 267, {
    gaze: Math.max(-2, Math.min(2, (x - 267) / 16)),
    tilt,
    dip: 4 * recoil - reach * 2,
    shut: blinkAt(t, 1.39, 3.46, 3.73),
    grin: t > 2.32 && t < 3.2,
  })
  const front =
    mitten(247, 44, 0.9, -7, n) +
    line('M286 43L' + (286 + reach * 14) + ' ' + (43 - 15 * reach), forest, 8) +
    mitten(286 + reach * 14, 43 - 17 * reach, 0.9, 17 + 24 * reach, n, reach > 0.45)
  const fly = alpha(
    ease(t, 0.1, 0.36) * (1 - ease(t, 4.6, 5.02)),
    note(x, y, 0.94, sin(t * 5) * 13, wings(t, n)),
  )
  return (
    g.back +
    g.ledge +
    alpha(g.visible, front) +
    fly +
    glint(t, 296, 12, 0.61, gold, 3.35) +
    glint(t, 238, 3, 0.53, gold, 3.57)
  )
}
function water(t, n) {
  const pour = ease(t, 1.02, 1.45) * (1 - ease(t, 2.94, 3.35))
  const look = ease(t, 0.85, 1.4) * (1 - ease(t, 3.8, 4.34))
  const g = host(t, n, 111, {
    gaze: look * 1.74,
    tilt: 8 * look - 15 * ease(t, 3.09, 3.61),
    dip: 1.4 * sin(t * 4) + pour * 1.3,
    grin: t > 3.2 && t < 4.54,
  })
  const blue = '#2D8BAF',
    sky = '#80D5DC'
  const can = note(
    141,
    34,
    1,
    -8 + 32 * pour,
    line('M-8 -6H-16V4H-7', blue, 3.5) +
      path('M5-3L20-14H24V-9L8 6Z', blue) +
      path('M15-14L21-18L28-9L22-5Z', sky) +
      rect(-11, -9, 22, 19, blue, 2) +
      rect(-8, -7, 11, 14, sky, 1) +
      rect(-12, -10, 24, 4, '#7CD4D9', 1) +
      rect(-5, -10, 5, 4, ice),
  )
  let drops = ''
  for (let j = 0; j < 13; j++) {
    const f = between(t, 1.42 + j * 0.112, 1.83 + j * 0.112)
    if (f > 0 && f < 1) {
      drops += rect(168 + (j % 3) * 2 + 6 * f, 34 + 8 * f * f - 4 * f, 2.5, 4, blue, 1)
    }
  }
  const grow = ease(t, 1.89, 3.43) * (1 - ease(t, 4.35, 4.82))
  const seedling = note(
    177,
    45,
    grow,
    2 * sin(t * 3) - 6,
    culm(-3, -27, 28, 6) +
      smallLeaf(-1, -19, 0.65) +
      flip(-1, smallLeaf(2, -11, 0.64)) +
      group(-1, -27, 0.49, sprig()),
  )
  const hands = mitten(92, 43, 0.9, -22, n) + mitten(127, 36, 0.81, 10, n)
  return (
    g.back +
    seedling +
    g.ledge +
    alpha(g.visible, can + hands) +
    drops +
    glint(t, 164, 8, 0.63, gold, 3.11) +
    glint(t, 191, -2, 0.55, shoot, 3.47)
  )
}
function readBook(t, n) {
  const fix = ease(t, 0.22, 0.83) * (1 - ease(t, 4.1, 4.73))
  const gaze = key(t, [
    [0, 0],
    [0.83, -1.75],
    [1.8, 1.7],
    [2.16, 1.7],
    [2.44, -1.6],
    [3.66, 1.72],
    [4.17, 0.8],
    [5, 0],
  ])
  const g = host(t, n, 279, {
    gaze,
    tilt: gaze * 3.2,
    dip: 1.9 + Math.cos(5 * t),
    shut: blinkAt(t, 1.23, 2.31, 3.42, 4.3),
  })
  const sheet = (dir, col) =>
    flip(
      dir,
      path('M0 5V-12L8-16H19V1H8Z', col) +
        path('M0 3L7-1H20V-15H23V4H8L0 8Z', n ? '#B094F4' : '#6845AE') +
        line('M5-9L9-11H16M5-5L9-7H15', '#C99753', 1.3),
    )
  const f = between(t, 1.85, 2.48)
  const page = path(
    'M0 4V-13L' +
      cos(f * pi) * 16 +
      ' ' +
      (-16 - 7 * sin(f * pi)) +
      'V' +
      (-1 - 5 * sin(f * pi)) +
      'Z',
    '#FFEDAB',
  )
  const book = note(
    278,
    42 + 3 * (1 - fix),
    0.938,
    gaze * 1.3,
    sheet(-1, '#FFE9C4') +
      sheet(1, '#FFF6DA') +
      page +
      rect(-2, 1, 4, 7, '#8058BE', 0.5) +
      rect(9, -16, 4, 7, red),
  )
  const arms =
    mitten(257, 40, 0.75, -11, n) + mitten(300, 40 - 4 * pivot(t, 1.85, 2.4), 0.74, 7, n)
  return g.back + g.ledge + alpha(g.visible, book + arms) + glint(t, 311, 4, 0.73, gold, 3.64)
}
function cup(t, n) {
  const sip = pivot(t, 1.12, 2.3) + pivot(t, 2.49, 3.72)
  const g = host(t, n, 278, {
    gaze: 0.4,
    tilt: 3 - 7 * sip,
    dip: 2 * sip - 2 * at(t, 3.97, 0.21),
    shut: Math.max(blinkAt(t, 0.99, 4.16), Math.min(1, sip * 1.35)),
    grin: t > 3.57 && t < 4.33,
  })
  let vapor = ''
  for (const offset of [0, 0.45]) {
    for (let j = 0; j < 5; j++) {
      const f = between(t, 0.44 + j * 0.82 + offset, 1.27 + j * 0.82 + offset)
      if (f <= 0 || f >= 1) continue
      vapor += alpha(
        sin(pi * f) * 0.72,
        group(
          -6 - offset * 10 - 3 * sin(5 * f),
          -12 - 20 * f,
          0.75,
          path('M0 0V-5H-3V-11H0V-14H3V-9H1V-6H3V0Z', n ? white : '#729C96'),
        ),
      )
    }
  }
  const mug = note(
    278.5,
    39 - 6 * sip,
    0.95,
    -5 * sip,
    vapor +
      line('M10-6H16V3H10', leaf, 3.1) +
      rect(-11, -10, 23, 18, leaf, 3) +
      rect(-9, -10, 11, 16, '#39BC7B', 2) +
      rect(-12, -10, 25, 4, lime, 1) +
      rect(-9, -10, 19, 2, '#9D5B3D') +
      path('M-3-2H-1V-4H2V-5H6V-2H3V0H1V2H-3Z', cream) +
      mitten(-13, 3, 0.74, -28, n) +
      mitten(13, 3, 0.76, 21, n),
  )
  return g.back + g.ledge + alpha(g.visible, mug) + glint(t, 248, 0, 0.69, gold, 3.94)
}
function roll(t, n) {
  const progress = between(t, 0.87, 3.35)
  const a = ease(t, 0.87, 3.35)
  const y0 = key(t, [
    [0, 91],
    [0.17, 91],
    [0.51, 16],
    [0.74, 21],
    [0.9, 19],
    [1.31, 16],
    [1.77, 17],
    [2.1, 4],
    [2.52, 16],
    [3.32, 17],
    [3.47, 22],
    [3.72, 15],
    [3.94, 18],
    [4.39, 18],
    [4.56, 15],
    [4.97, 91],
  ])
  const spin = 720 * a
  const x = 290 - 184 * a
  const airborne = sin(progress * pi * 4)
  const core = outline(
    'M-23-12V-17H-13V-22H11V-18H19V-13H23V13H18V19H10V23H-11V19H-19V12H-23Z',
    cream,
    tea,
    1.35,
  )
  const pawPads = ease(t, 0.65, 0.98) * (1 - ease(t, 3.38, 3.64))
  const limbs =
    mitten(-16, 14, 0.98, -25, n, true) +
    mitten(16, 14, 0.98, 25, n, true) +
    mitten(-24, 6, 0.74, 10, n, pawPads > 0.12) +
    mitten(24, 6, 0.74, 7, n, pawPads > 0.12)
  const face = group(
    0,
    9,
    0.791,
    pandaHead(
      n,
      'base',
      t,
      0,
      airborne * 4,
      t > 0.98 && t < 3.34 ? 2 : blinkAt(t, 0.72, 3.58, 4.2),
      progress > 0.03,
    ),
  )
  const ball = mask('rolling', 58, 305, 51, note(x, y0, 1, -spin, core + limbs + face))
  return (
    ball +
    baseWord(n) +
    glint(t, 138, 1, 0.75, gold, 3.39) +
    glint(t, 82, -7, 0.62, shoot, 3.59) +
    glint(t, 129, -4, 0.51, gold, 3.84)
  )
}
const forest = '#142C29',
  coal = '#102420',
  gloss = '#35534B',
  cream = '#FFFEF8'
const pi = Math.PI,
  sin = Math.sin,
  cos = Math.cos
const decor = (night) => (night ? '#99DABF' : leaf)
const alpha = (value, content) =>
  value <= 0 ? '' : '<g opacity="' + value + '">' + content + '</g>'
const angle = (x, body) => rotate(x, 0, 0, body)
const note = (x, y, z, a, content) => group(x, y, z, angle(a, content))
const pivot = (t, a, b) => Math.sin(pi * between(t, a, b))
const at = (t, t0, width = 0.12) => pivot(t, t0 - width, t0 + width)
const blinkAt = (t, ...centers) =>
  Math.max(...centers.map((x) => Math.min(1, at(t, x) * 1.14)))
const baseWord = (night, event = 'base') => {
  const p = palettes[+night]
  const ambo = word('amboo', 68, 86, 82, p.ink, -2, 'SemiBold', 16)
  return (
    group(13, 26, 0.951, bambooB(night, event)) +
    ambo[0] +
    word('Launcher', ambo[1] + 12, 85, 64, p.minor, -1.4, 'Medium', 0)[0]
  )
}
function mitten(x, y, k, a, night, pads = false) {
  const outer = night ? '#699481' : charcoal
  let face =
    outline('M-8-3H-6V-7H-3V-8H4V-6H7V-3H8V4H5V7H-5V5H-8Z', forest, outer, 1) +
    path('M-6-3V-5H-3V-7H2V-5H-1V-3Z', gloss)
  if (pads)
    face +=
      rect(-3, -1, 6, 5, rose, 1) +
      rect(-5, -4, 2, 2, rose) +
      rect(-1, -5, 2, 2, rose) +
      rect(3, -4, 2, 2, rose)
  else face += rect(-4, 3, 1.5, 2, '#80A295') + rect(0, 3, 1.5, 2, '#80A295')
  return note(x, y, k, a, face)
}
function sleepyZ(t, x, y, t0, size, night) {
  const f = between(t, t0, t0 + 0.99)
  const z = path('M0 0H10V3H8V5H6V7H4V8H10V11H0V8H2V6H4V4H6V3H0Z', decor(night))
  return alpha(
    Math.min(1, sin(f * pi) * 1.6),
    note(
      x + f * 16 + sin(f * 2 * pi) * 1.5,
      y - f * 30,
      (0.42 + f * 0.68) * size,
      4 - f * 14,
      z,
    ),
  )
}
function mask(name, x, w, low, art) {
  const code =
    '<defs><clipPath id="' +
    name +
    '"><rect x="' +
    x +
    '" y="-32" width="' +
    w +
    '" height="' +
    (low + 32) +
    '"/></clipPath></defs>'
  return code + '<g clip-path="url(#' + name + ')">' + art + '</g>'
}
function sleep(t, night) {
  const up = key(t, [
    [0, 0],
    [0.12, 0],
    [0.63, 1.04],
    [0.9, 1],
    [4.4, 1],
    [4.57, 1.02],
    [4.99, 0],
  ])
  const flop = key(t, [
    [0, 0],
    [0.62, 0],
    [1.18, 1.06],
    [1.42, 1],
    [4.43, 1],
    [4.96, 0.7],
  ])
  const snooze = ease(t, 0.92, 1.25)
  const breath = sin(t * 4.7) * snooze
  const dip = at(t, 1.17, 0.14)
  const z = 60 * (1 - up)
  const x = 249 - 17 * flop
  const y = z + 37 + 8 * flop + 1.2 * breath + dip
  const tilt = -4 - 16 * flop + 1.6 * breath
  const eyelid = Math.max(blinkAt(t, 0.81), snooze * (snooze > 0.92 ? 2 : 1))
  const twitch = at(t, 2.55, 0.2) - at(t, 2.92, 0.2)
  let back =
    group(
      267,
      z + 42,
      1,
      note(
        36,
        -10 - 2.8 * breath,
        0.87,
        8 * twitch,
        outline('M-8-5H-4V-8H4V-5H7V4H4V7H-5V4H-8Z', cream, tea, 1.25),
      ) +
        group(
          0,
          -breath * 1.5,
          1,
          outline(
            'M-32 11V-10H-27V-17H-19V-22H-7V-25H13V-22H22V-17H30V-10H34V11Z',
            mint,
            tea,
            1.25,
          ) +
            path('M-30 0V-10H-26V-16H-19V-21H-7V-24H12V-21H21V-16H27V0Z', cream) +
            path('M-32 10V-17H-23V-22H-14V-24H-3V-21H-1V-15H-6V-8H-9V10Z', charcoal) +
            path('M17-20H24V-17H30V-11H34V10H14V-5H11V-14H14V-18H17Z', forest),
        ),
    ) + group(x, y, 0.965, pandaHead(night, 'base', t, -0.35, tilt, eyelid, false))
  let front =
    mitten(216 + 6 * (1 - flop), 43 + dip + breath * 0.33, 0.91, -18 + breath * 3, night) +
    mitten(258, 44 + 2 * dip + breath * 0.5, 0.88, 20 - breath * 2, night) +
    note(296, 40, 1, -9 + twitch * 20, mitten(6, 4, 0.95, 5, night))
  back = mask('bed', 174, 166, 52, back)
  front = alpha(ease(up, 0.67, 0.96), front)
  for (const off of [1.46, 2.04, 2.61, 3.24, 3.82]) {
    front += alpha(
      1 - ease(t, 4.35, 4.82),
      sleepyZ(t, 265, 9, off, off === 2.04 ? 1.2 : 0.9, night),
    )
  }
  return alpha(ease(up, 0.06, 0.22), back) + baseWord(night) + front
}

// Foot contacts are linear relative to the moving torso. During recovery,
// heel/toe positions clear the letter tops, then return for the next step.
const footTrack = [
  [5, 0, 11],
  [2.5, 0, 3],
  [0, 0, 0],
  [-2.5, 0, -6],
  [-5, 0, -15],
  [-4, -3, -25],
  [0, -5, 0],
  [4, -3, 19],
  [5, 0, 11],
]
function footPose(phase) {
  const tick = (((phase % 1) + 1) % 1) * 8,
    i = Math.floor(tick)
  return footTrack[i].map((value, k) => value + (footTrack[i + 1][k] - value) * (tick - i))
}
function walkingLeg(x, cycle, far, travel, lift, angle, bob) {
  const [dx, dy, phi] = footPose(cycle)
  const front = x > 0
  const lag = far ? 3 : 0
  const landing = front ? 176 + lag : 193 + lag
  const release = front ? 191 + lag : 207 + lag
  const stepOn = ease(travel, landing - 12, landing)
  const stepOff = ease(travel, release, release + 11)
  const plant = stepOn - stepOff
  const wx = 194 + (far ? 2 : -2)
  const toeX = (x + dx) * (1 - plant) + (wx - travel) * plant
  const recovery = sin(pi * stepOn) + sin(pi * stepOff)
  const toeY = dy * (1 - plant) + lift - 17.5 * plant - recovery * 3
  const ink = far ? '#34564B' : charcoal
  const ry = -12 + bob + x * sin((angle * pi) / 180)
  const knee = front ? -2 : 2
  return (
    line(
      'M' +
        x +
        ' ' +
        ry +
        'L' +
        ((x + toeX) / 2 + knee) +
        ' ' +
        ((ry + toeY) * 0.5 - 1) +
        'L' +
        toeX +
        ' ' +
        (toeY - 3),
      ink,
      7.6,
    ) +
    note(
      toeX,
      toeY,
      1,
      phi * (1 - plant),
      path('M-4-6H2V-4H5V0H-4Z', ink) + rect(2, -2, 2, 2, '#698C7E'),
    )
  )
}
function stride(phase, travel, lift, angle, t, night, rest = 0) {
  const air = lift / 18
  const bob = (1.1 + 1.3 * cos(phase * 4 * pi)) * (1 - air)
  const headBob = 1.25 * sin((phase - 0.14) * 4 * pi) * (1 - air)
  const rumpY = -15 + bob
  const body = group(
    -5,
    rumpY,
    1,
    note(
      -17,
      -2 + cos(phase * 2 * pi),
      0.88,
      9 * sin(phase * 2 * pi),
      outline('M-5-4H-2V-6H3V-4H5V3H2V5H-4Z', cream, tea, 1.3),
    ) +
      outline('M-17 3V-6H-14V-9H-9V-12H6V-10H13V-6H17V5H13V7H-13V4Z', mint, tea, 1.1) +
      path('M-14 1V-6H-9V-11H7V-9H12V0Z', cream) +
      path('M-18 3V-4H-15V-9H-8V-5H-5V4H-8V7H-15V5Z', charcoal) +
      path('M3-10H10V-8H15V-4H18V7H6V2H3Z', charcoal),
  )
  const face = group(
    17,
    -8 + headBob + rest + angle * 0.175,
    0.71,
    pandaHead(
      night,
      'base',
      t,
      1.9 - rest * 0.3,
      5 + 3 * sin(phase * 2 * pi) - 3 * air + angle * 0.35,
      blinkAt(t, 0.78, 2.71, 4.05),
      t > 2.47 && t < 3.1,
    ),
  )
  const leg = (x, step, far = false) =>
    walkingLeg(x, phase + step, far, travel, lift, angle, bob)
  return (
    leg(-12, 0.5, true) +
    leg(7, 0.25, true) +
    rotate(angle, 0, -15, body) +
    leg(-14, 0) +
    leg(5, 0.75) +
    face
  )
}
function walk(t, night) {
  const progress = between(t, 0.48, 4.18)
  const x = 95 + 195 * progress
  const up = key(t, [
    [0, 0],
    [0.12, 0],
    [0.42, 1.06],
    [0.62, 1],
    [4.32, 1],
    [4.48, 1.055],
    [4.94, 0],
  ])
  const ground = 43 + 51 * (1 - up)
  const lift = key(x, [
    [95, 0],
    [156, 0],
    [168, 5],
    [176, 10],
    [188, 17],
    [197, 17.5],
    [207, 11],
    [215, 4],
    [222, 0],
  ])
  const angle = key(x, [
    [95, 0],
    [156, 0],
    [171, -19],
    [177, -17],
    [191, 0],
    [197, 0],
    [209, 18],
    [222, 0],
  ])
  const phase = (x - 95) / 20
  const step = group(
    x,
    ground - lift,
    1,
    stride(phase, x, lift, angle, t, night, at(t, 4.32, 0.17) * 3),
  )
  let puff = ''
  for (const at of [0.78, 1.35, 3.22, 3.73]) {
    const f = between(t, at, at + 0.32)
    if (f > 0 && f < 1) {
      puff += alpha(
        1 - f,
        rect(95 + ((at - 0.48) * 195) / 3.7 - 21 - 9 * f, 40 - 4 * f, 3, 3, decor(night)),
      )
    }
  }
  return mask('walkway', 54, 305, 50, step) + baseWord(night) + puff
}

const gestures = {
  sleep,
  walk,
  snack,
  butterfly,
  water,
  roll,
  read: readBook,
  tea: cup,
  base: (t, n) => living(t, n, 'base'),
  snow: (t, n) => living(t, n, 'snow'),
  spooky: (t, n) => living(t, n, 'spooky'),
}

// SVG frames are single lines so the player can index a clip once on load.
const check = process.argv.includes('--check')
function save(name, body) {
  const dest = new URL(name + '.svg.gz', output)
  if (check) {
    if (gunzipSync(readFileSync(dest)).toString() !== body) {
      throw new Error('Regenerate brand artwork for ' + name)
    }
  } else {
    writeFileSync(dest, gzipSync(body, { level: 9 }))
  }
}

if (!check) mkdirSync(output, { recursive: true })

for (const theme of ['light', 'dark']) {
  const night = theme === 'dark'
  for (const [action, draw] of Object.entries(gestures)) {
    const frames = Array.from({ length: 128 }, (_, i) => {
      const pose = draw(i / 25, night)
      return svg(632, 148, group(0, 36, 1, pose), 2)
    })
    save(action + '-' + theme, frames.join('\n'))
  }

  for (const holiday of ['base', 'snow', 'spooky']) {
    const mark = group(26, 34, 1.06, bambooB(night, holiday))
    save('mark-' + holiday + '-' + theme, svg(112, 112, mark, 3))
  }
}
