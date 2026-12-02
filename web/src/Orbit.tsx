import { useEffect, useRef } from 'react'
import type { Theme } from './config'

export function Orbit({ theme }: { theme: Theme }) {
  const canvas = useRef<HTMLCanvasElement>(null)
  useEffect(() => {
    const element = canvas.current!
    const context = element.getContext('2d')
    if (!context) return
    const ctx = context
    function draw() {
      const { width, height } = element.getBoundingClientRect()
      if (width === 0 || height === 0) return
      const ratio = Math.min(window.devicePixelRatio || 1, 2)
      element.width = Math.ceil(width * ratio)
      element.height = Math.ceil(height * ratio)
      ctx.setTransform(ratio, 0, 0, ratio, width * ratio / 2, height * ratio / 2)
      const palette = getComputedStyle(element)
      if (theme === 'chronoai') {
        // Plot a perspective dot field. The surface rises and falls along its diagonals.
        const step = Math.max(6, width / 72)
        const accent = palette.getPropertyValue('--accent').trim()
        const highlight = palette.getPropertyValue('--text-accent').trim()
        for (let row = 0; row < 33; row++) {
          const depth = row / 32
          const perspective = 0.64 + depth * 0.46
          ctx.fillStyle = depth < 0.38 ? accent : highlight
          for (let x = -width * 0.66; x < width * 0.66; x += step) {
            const phase = x / width * 8 - depth * 5
            const y = height * ((depth - 0.5) * 0.72 + Math.sin(phase) * 0.18)
            const radius = Math.max(0.6, step * (0.10 + 0.095 * depth))
            ctx.beginPath()
            ctx.arc(x * perspective, y, radius, 0, Math.PI * 2)
            ctx.fill()
          }
        }
        return
      }
      const scale = Math.min(width / 2.85, height / 2.16)
      const hue = palette.getPropertyValue('--art').trim()
      function center(t: number) {
        const radius = 0.73 + 0.27 * Math.cos(3 * t)
        const x = radius * Math.cos(2 * t)
        const y = radius * Math.sin(2 * t)
        const z = 0.49 * Math.sin(3 * t)
        return [x * 0.94 + y * 0.34, -x * 0.24 + y * 0.66 + z * 0.72, x * 0.25 - y * 0.68 + z * 0.69]
      }
      const rings = Array.from({ length: 240 }, (_, index) => {
        const t = index * Math.PI * 2 / 240
        const [x, y, z] = center(t)
        const next = center(t + 0.001)
        const dx = next[0] - x, dy = next[1] - y, dz = next[2] - z
        const length = Math.hypot(dx, dy, dz)
        const face = Math.abs(dz) / length
        const radius = scale * 0.205
        return { x: x * scale, y: y * scale, z, radius, minor: Math.max(radius * face, 0.8), angle: Math.atan2(dy, dx) + Math.PI / 2 }
      }).sort((a, b) => a.z - b.z)
      for (const ring of rings) {
        const { x, y, radius, minor, angle } = ring
        ctx.save()
        ctx.translate(x, y)
        ctx.rotate(angle)
        const metal = ctx.createLinearGradient(-radius, -minor, radius, minor)
        const light = 15 + 8 * ring.z
        metal.addColorStop(0, 'hsl(' + hue + ' 78% 73%)')
        metal.addColorStop(0.18, 'hsl(' + hue + ' 85% 87%)')
        metal.addColorStop(0.31, 'hsl(' + hue + ' 65% 40%)')
        metal.addColorStop(0.56, 'hsl(' + hue + ' 66% ' + light + '%)')
        metal.addColorStop(0.87, 'hsl(' + hue + ' 77% 59%)')
        metal.addColorStop(1, 'hsl(' + hue + ' 89% 81%)')
        ctx.beginPath()
        ctx.ellipse(0, 0, radius, minor, 0, 0, Math.PI * 2)
        ctx.fillStyle = metal
        ctx.fill()
        ctx.strokeStyle = 'hsl(' + hue + ' 58% 17%)'
        ctx.lineWidth = Math.max(0.55, scale * 0.005)
        ctx.stroke()
        ctx.restore()
      }
    }
    const observer = new ResizeObserver(draw)
    observer.observe(element)
    draw()
    return () => observer.disconnect()
  }, [theme])
  return <canvas className="orbit" ref={canvas} aria-hidden="true" />
}
