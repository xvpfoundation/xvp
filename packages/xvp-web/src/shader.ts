import { valid_picture } from '../generated/xvp.js'
import type { VideoShader } from './sdk'

const vertex = `#version 300 es
layout(location=0) in vec2 p;
out vec2 screen;
void main(){
  screen = vec2(p.x, 1.0-p.y);
  gl_Position = vec4(p*2.0-1.0,0.0,1.0);
}`

const fragment = `#version 300 es
precision highp float;
in vec2 screen;
out vec4 color;
uniform sampler2D picture;
uniform float seconds;
uniform vec4 view;
uniform vec4 region;
uniform int fieldMode;
const float pi=3.141592653589793;
vec2 project(vec2 uv) {
  if(view.z==0.0) return uv;
  vec2 p = (uv*2.0-1.0)*view.z;
  vec3 ray = normalize(vec3(p.x,-p.y/view.w,1.0));
  float y = ray.y*cos(view.y) + ray.z*sin(view.y);
  float z = ray.z*cos(view.y) - ray.y*sin(view.y);
  float angle = abs(ray.x)+abs(z)>0.000001 ? atan(ray.x,z) : 0.0;
  return vec2(fract(0.5+(angle+view.x)/(2.0*pi)),0.5-asin(clamp(y,-1.0,1.0))/pi);
}
// Sample just the chosen field. Both texture lookups land at exact
// scanline centers, so a moving edge never blends with the other field.
vec3 readPicture(vec2 coord) {
  if(fieldMode==0) return texture(picture,coord).rgb;
  float rows=float(textureSize(picture,0).y);
  float parity=fieldMode>0 ? 0.0 : 1.0;
  float first=region.y*rows+0.5+parity;
  float last=floor((region.w*rows-1.0-parity)*0.5);
  float y=clamp((coord.y*rows-first)*0.5,0.0,last);
  float line=abs(fieldMode)==1 ? floor(y) : floor(y+0.5);
  vec2 a=vec2(coord.x,(first+2.0*line)/rows);
  vec3 rgb=texture(picture,a).rgb;
  if(abs(fieldMode)==2 || line>=last) return rgb;
  return mix(rgb,texture(picture,a+vec2(0.0,2.0/rows)).rgb,fract(y));
}
vec3 shade(vec3 rgb,vec2 uv,float time);
void main() {
  vec2 uv=project(screen);
  vec2 edge=0.5/vec2(textureSize(picture,0));
  vec2 coord=clamp(region.xy+region.zw*uv,region.xy+edge,region.xy+region.zw-edge);
  color=vec4(shade(readPicture(coord),uv,seconds),1.0);
}
`
const identity = 'vec3 shade(vec3 rgb,vec2 uv,float time){return rgb;}'

export function shaderSettings(options: VideoShader) {
  const { width, height, interpolation = 'linear', source = identity, panorama, stereo } = options
  if (
    !Number.isInteger(width) ||
    !Number.isInteger(height) ||
    width > 8192 ||
    height > 8192 ||
    width <= 0 ||
    height <= 0 ||
    !valid_picture(width, height)
  )
    throw new RangeError('Invalid shader output dimensions.')
  if (
    (interpolation !== 'nearest' && interpolation !== 'linear') ||
    typeof source !== 'string' ||
    source.length > 16384
  )
    throw new TypeError('Invalid shader options.')
  const field = options.deinterlace
  if (field !== undefined && field !== 'top' && field !== 'bottom')
    throw new TypeError('Invalid field selection.')
  const fieldMode =
    field === undefined ? 0 : (field === 'top' ? 1 : -1) * (interpolation === 'nearest' ? 2 : 1)
  let view = [0, 0, 0, width / height]
  if (panorama !== undefined) {
    const { yaw, pitch, fieldOfView } = panorama
    if (
      ![yaw, pitch, fieldOfView].every(Number.isFinite) ||
      Math.abs(yaw) > 180 ||
      Math.abs(pitch) > 90 ||
      fieldOfView < 10 ||
      fieldOfView > 150
    )
      throw new RangeError('Invalid panorama angles.')
    const rad = Math.PI / 180
    view = [yaw * rad, pitch * rad, Math.tan((fieldOfView * rad) / 2), width / height]
  }
  let region = [0, 0, 1, 1]
  if (stereo !== undefined) {
    const { layout, eye } = stereo
    if (
      (layout !== 'side-by-side' && layout !== 'top-bottom') ||
      (eye !== 'left' && eye !== 'right')
    )
      throw new TypeError('Invalid stereo view.')
    const at = eye === 'left' ? 0 : 0.5
    region = layout === 'side-by-side' ? [at, 0, 0.5, 1] : [0, at, 1, 0.5]
  }
  return { width, height, source, interpolation, view, region, fieldMode }
}
type Settings = ReturnType<typeof shaderSettings>

// One private WebGL context per active effect. Moving the view updates
// uniforms without relinking the program or retaining decoded frames.
export class Shader {
  private readonly canvas = document.createElement('canvas')
  private readonly gl: WebGL2RenderingContext
  private readonly program: WebGLProgram
  private readonly triangle: WebGLBuffer
  private readonly texture: WebGLTexture
  private inputWidth = 0
  private inputHeight = 0
  private readonly view: WebGLUniformLocation | null
  private readonly region: WebGLUniformLocation | null
  private readonly fieldMode: WebGLUniformLocation | null
  private readonly seconds: WebGLUniformLocation | null

  constructor(
    public settings: Settings,
    private readonly lost: () => void,
  ) {
    const gl = this.canvas.getContext('webgl2', {
      alpha: false,
      depth: false,
      stencil: false,
      antialias: false,
    })
    if (!gl) throw new Error('WebGL 2 unavailable.')
    this.gl = gl
    try {
      const program = gl.createProgram()
      if (!program) throw new Error('Cannot create shader program.')
      const attach = (type: number, code: string) => {
        const shader = gl.createShader(type)
        if (!shader) throw new Error('Cannot create shader.')
        gl.shaderSource(shader, code)
        gl.compileShader(shader)
        gl.attachShader(program, shader)
        gl.deleteShader(shader)
      }
      attach(gl.VERTEX_SHADER, vertex)
      attach(gl.FRAGMENT_SHADER, fragment + settings.source)
      gl.linkProgram(program)
      if (!gl.getProgramParameter(program, gl.LINK_STATUS))
        throw new Error('Cannot compile video shader.')
      const texture = gl.createTexture()
      if (!texture) throw new Error('Cannot create video texture.')
      // Attribute zero avoids emulation on desktop OpenGL.
      const triangle = gl.createBuffer()
      if (!triangle) throw new Error('Cannot create shader geometry.')
      this.triangle = triangle
      gl.bindBuffer(gl.ARRAY_BUFFER, triangle)
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 2, 0, 0, 2]), gl.STATIC_DRAW)
      gl.enableVertexAttribArray(0)
      gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0)
      this.program = program
      this.texture = texture
      gl.useProgram(program)
      this.view = gl.getUniformLocation(program, 'view')
      this.fieldMode = gl.getUniformLocation(program, 'fieldMode')
      this.seconds = gl.getUniformLocation(program, 'seconds')
      this.region = gl.getUniformLocation(program, 'region')
      gl.bindTexture(gl.TEXTURE_2D, texture)
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
      this.canvas.addEventListener('webglcontextlost', lost)
    } catch (error) {
      gl.getExtension('WEBGL_lose_context')?.loseContext()
      throw error
    }
  }

  draw(original: HTMLCanvasElement, position: number) {
    const { canvas, gl, settings } = this
    const { width, height, view, region, interpolation } = settings
    const resized = canvas.width !== width || canvas.height !== height
    if (canvas.width !== width) canvas.width = width
    if (canvas.height !== height) canvas.height = height
    if (
      gl.drawingBufferWidth !== width ||
      gl.drawingBufferHeight !== height ||
      (settings.fieldMode !== 0 && original.height * region[3]! < 2) ||
      (region[2] === 0.5 && original.width % 2) ||
      (region[3] === 0.5 && original.height % 2)
    )
      throw new Error('Invalid video shader size.')
    gl.viewport(0, 0, width, height)
    gl.uniform4fv(this.view, view)
    gl.uniform4fv(this.region, region)
    gl.uniform1i(this.fieldMode, settings.fieldMode)
    gl.uniform1f(this.seconds, position)
    const filter = interpolation === 'linear' ? gl.LINEAR : gl.NEAREST
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter)
    const allocate = this.inputWidth !== original.width || this.inputHeight !== original.height
    if (allocate) {
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, original)
      this.inputWidth = original.width
      this.inputHeight = original.height
    } else {
      gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, original)
    }
    gl.drawArrays(gl.TRIANGLES, 0, 3)
    if (gl.isContextLost() || ((resized || allocate) && gl.getError() !== gl.NO_ERROR))
      throw new Error('Shader output unavailable.')
    return canvas
  }

  close() {
    const { gl } = this
    this.canvas.removeEventListener('webglcontextlost', this.lost)
    gl.deleteBuffer(this.triangle)
    gl.deleteTexture(this.texture)
    gl.useProgram(null)
    gl.deleteProgram(this.program)
    if (!gl.isContextLost()) gl.getExtension('WEBGL_lose_context')?.loseContext()
  }
}
