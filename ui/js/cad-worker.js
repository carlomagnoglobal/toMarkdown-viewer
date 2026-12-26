// Turns STEP and IGES files into triangles, away from the page: it can take long.
importScripts('../vendor/occt/occt-import-js.js');
onmessage = async ({ data: { bytes, iges } }) => {
  try {
    const cad = await occtimportjs({ locateFile: (name) => new URL('../vendor/occt/' + name, location.href).href });
    const read = iges ? cad.ReadIgesFile : cad.ReadStepFile;
    const result = read(new Uint8Array(bytes), { linearDeflectionType: 'bounding_box_ratio', linearDeflection: .001, angularDeflection: .5 });
    const meshes = (result.success ? result.meshes : []).map(m => ({
      color: m.color, position: Float32Array.from(m.attributes.position.array), normal: m.attributes.normal && Float32Array.from(m.attributes.normal.array), index: Uint32Array.from(m.index.array),
    }));
    postMessage({ ok: result.success, meshes }, meshes.flatMap(m => [m.position.buffer, m.index.buffer, ...(m.normal ? [m.normal.buffer] : [])]));
  } catch (e) { postMessage({ error: String(e?.message || e) }); }
};
