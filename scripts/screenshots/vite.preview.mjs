// Serves the built admin UI (ui/dist) and proxies /api to the gateway under capture.
// Used by ui.sh: run from ui/ with `vite preview --config ../scripts/screenshots/vite.preview.mjs`.
const target = `http://127.0.0.1:${process.env.ULTRALLM_SHOT_PORT || 59400}`
export default {
  preview: {
    host: '127.0.0.1',
    port: Number(process.env.ULTRALLM_SHOT_UI_PORT || 59410),
    strictPort: true,
    proxy: {
      '^/api/': { target, changeOrigin: true, rewrite: (p) => p.replace(/^\/api/, '') },
    },
  },
}
