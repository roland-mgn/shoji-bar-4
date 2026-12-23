'use strict';
// Draws the glass and a light into one canvas, as the bar does: the glass first, the light over it.

const GLASS_FLOATS = 32;
class Painter {
  constructor(canvas) {
    this.canvas = canvas;
    const gl = this.gl = canvas.getContext('webgl2', { alpha: true, premultipliedAlpha: true, antialias: false, powerPreference: 'low-power' });
    if (!gl) throw new Error('This browser has no WebGL 2');
    this.programs = {};
    this.params = gl.createBuffer();
    this.where = gl.createBuffer();
    this.w = new Float32Array(8);
    this.p = new Float32Array(FLOATS);
    this.g = new Float32Array(GLASS_FLOATS);
    gl.bindVertexArray(gl.createVertexArray());
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    this.timer = gl.getExtension('EXT_disjoint_timer_query_webgl2');
  }
  program(kind) {
    if (this.programs[kind]) return this.programs[kind];
    const gl = this.gl, p = gl.createProgram();
    for (const [type, code] of [[gl.VERTEX_SHADER, SHADERS[kind].vert], [gl.FRAGMENT_SHADER, SHADERS[kind].frag]]) {
      const s = gl.createShader(type);
      gl.shaderSource(s, code); gl.compileShader(s); gl.attachShader(p, s);
    }
    gl.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(kind + ': ' + gl.getProgramInfoLog(p));
    gl.uniformBlockBinding(p, gl.getUniformBlockIndex(p, 'Params_block_0Fragment'), 0);
    gl.uniformBlockBinding(p, gl.getUniformBlockIndex(p, 'Where_block_1Fragment'), 1);
    return this.programs[kind] = p;
  }
  begin(width, height) {
    const c = this.canvas;
    if (c.width !== width || c.height !== height) { c.width = width; c.height = height; }
    this.gl.viewport(0, 0, width, height);
    this.gl.clearColor(0, 0, 0, 0);
    this.gl.clear(this.gl.COLOR_BUFFER_BIT);
  }
  /** `box` in whole screen pixels from the canvas's upper left corner. */
  draw(kind, data, box, scale, radius, opacity) {
    const gl = this.gl, H = this.canvas.height;
    this.w.set([box.w, box.h, box.x, H - box.y, scale, radius, opacity, 0]);
    gl.useProgram(this.program(kind));
    gl.bindBufferBase(gl.UNIFORM_BUFFER, 0, this.params);
    gl.bufferData(gl.UNIFORM_BUFFER, data, gl.DYNAMIC_DRAW);
    gl.bindBufferBase(gl.UNIFORM_BUFFER, 1, this.where);
    gl.bufferData(gl.UNIFORM_BUFFER, this.w, gl.DYNAMIC_DRAW);
    gl.viewport(box.x, H - box.y - box.h, box.w, box.h);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }
  /** Does `f`, and now and then asks the graphics chip how long that took: `this.took` in ms. */
  timed(f) {
    const gl = this.gl, t = this.timer;
    if (!t) return f();
    if (this.asked) {
      if (gl.getQueryParameter(this.asked, gl.QUERY_RESULT_AVAILABLE)) {
        if (!gl.getParameter(t.GPU_DISJOINT_EXT)) { (this.times ??= []).push(gl.getQueryParameter(this.asked, gl.QUERY_RESULT) / 1e6); if (this.times.length > 15) this.times.shift(); this.took = [...this.times].sort((a, b) => a - b)[this.times.length >> 1]; }
        gl.deleteQuery(this.asked); this.asked = null;
      }
      return f();
    }
    this.asked = gl.createQuery(); gl.beginQuery(t.TIME_ELAPSED_EXT, this.asked); f(); gl.endQuery(t.TIME_ELAPSED_EXT);
  }
  /** The dark glass with its rim and shadow: the bar's own liquid.wgsl. */
  glass(rect, box, scale, radius, black, alpha) {
    const g = this.g.fill(0);
    g.set(rect, 0); g.set([radius, alpha, black, 0], 12);
    g.set([11 / 255, 14 / 255, 20 / 255, 1, 0.52, 0.18, 0], 24);
    this.draw('glass', g, box, scale, 0, 1);
  }
}
