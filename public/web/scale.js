// GPU path for MP4 VideoFrames. The two DS screens occupy the top 3/8
// of the width. Use the same destination-to-source transform for both
// the title strip and the full picture; don't stretch the strip to fit.
const shader=`
@group(0) @binding(0) var video: texture_external;
@group(0) @binding(1) var<storage,read_write> pixels: array<u32>;
@compute @workgroup_size(8,8)
fn resize(@builtin(global_invocation_id) id: vec3u, @builtin(num_workgroups) groups: vec3u) {
  let width = groups.x * 8u;
  if (width == 256u && id.y >= 18u) { return; }
  let w = f32(textureDimensions(video).x);
  let scale = mat2x2f(w/512., 0., 0., floor(w*0.375+0.5)/192.);
  let lo = scale * vec2f(id.xy);
  let hi = scale * vec2f(id.xy+vec2u(1));
  // Integrate the entire source footprint, including fractional border
  // pixels. A single bilinear tap loses thin text and marker edges.
  var rgb = vec3f(0.);
  for (var y=u32(lo.y); y<u32(ceil(hi.y)); y++) {
    let dy = min(hi.y,f32(y+1u)) - max(lo.y,f32(y));
    for (var x=u32(lo.x); x<u32(ceil(hi.x)); x++) {
      let dx = min(hi.x,f32(x+1u)) - max(lo.x,f32(x));
      rgb += clamp(textureLoad(video,vec2u(x,y)).rgb,vec3f(0.),vec3f(1.)) * (dx*dy);
    }
  }
  let area = (hi.x-lo.x)*(hi.y-lo.y);
  pixels[id.y*width+id.x] = pack4x8unorm(vec4f(rgb/area,1.));
}`;

export async function gpuScaler(){
  const adapter=await navigator.gpu?.requestAdapter();
  if(!adapter || adapter.info?.isFallbackAdapter)return null;
  return createScaler(await adapter.requestDevice());
}

export async function createScaler(device){
  const pipeline=await device.createComputePipelineAsync({layout:'auto',compute:{module:device.createShaderModule({code:shader}),entryPoint:'resize'}});
  const size=512*192*4;
  const output=device.createBuffer({size,usage:GPUBufferUsage.STORAGE|GPUBufferUsage.COPY_SRC});
  // Queue order protects the shared output. Each in-flight copy has its
  // own staging buffer; only the requested RGBA bytes cross back to JS.
  const pool=[];
  let failed=false;
  device.lost.then(()=>{failed=true;});
  return async(frame,band)=>{
    if(failed)return null;
    const bytes=band?256*18*4:size;
    const read=pool.pop()??device.createBuffer({size,usage:GPUBufferUsage.MAP_READ|GPUBufferUsage.COPY_DST});
    device.pushErrorScope('validation');
    let check;
    try{
      const group=device.createBindGroup({layout:pipeline.getBindGroupLayout(0),entries:[
        {binding:0,resource:device.importExternalTexture({source:frame})},
        {binding:1,resource:{buffer:output}},
      ]});
      const encoder=device.createCommandEncoder();
      const pass=encoder.beginComputePass();
      pass.setPipeline(pipeline);pass.setBindGroup(0,group);
      pass.dispatchWorkgroups(band?32:64,band?3:24);pass.end();
      encoder.copyBufferToBuffer(output,0,read,0,bytes);
      device.queue.submit([encoder.finish()]);
      check=device.popErrorScope();
      const [error]=await Promise.all([check,read.mapAsync(GPUMapMode.READ,0,bytes)]);
      if(error || failed)throw error;
      const data=new Uint8ClampedArray(read.getMappedRange(0,bytes)).slice();
      read.unmap();pool.push(read);
      return data;
    }catch{
      if(!check)await device.popErrorScope();
      read.destroy();failed=true;
      return null; // caller still owns the live VideoFrame for Canvas
    }
  };
}
