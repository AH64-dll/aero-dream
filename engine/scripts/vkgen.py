#!/usr/bin/env python3
"""Writes crates/aero-gpu/src/vk.rs from the system's Vulkan registry: only the commands listed here, and the
structs, enums and constants that they or STRUCTS reach. Run it from engine/ after changing either list."""
import re, sys, xml.etree.ElementTree as ET
REG = '/usr/share/vulkan/registry/vk.xml'
INSTANCE = '''DestroyInstance EnumeratePhysicalDevices GetPhysicalDeviceProperties2 GetPhysicalDeviceFeatures2
GetPhysicalDeviceMemoryProperties GetPhysicalDeviceQueueFamilyProperties EnumerateDeviceExtensionProperties CreateDevice
GetDeviceProcAddr GetPhysicalDeviceSurfaceSupportKHR GetPhysicalDeviceSurfaceCapabilitiesKHR
GetPhysicalDeviceSurfaceFormatsKHR GetPhysicalDeviceSurfacePresentModesKHR DestroySurfaceKHR
CreateDebugUtilsMessengerEXT DestroyDebugUtilsMessengerEXT GetPhysicalDeviceFormatProperties2'''.split()
DEVICE = '''DestroyDevice GetDeviceQueue DeviceWaitIdle QueueSubmit2 QueuePresentKHR
CreateSwapchainKHR DestroySwapchainKHR GetSwapchainImagesKHR AcquireNextImageKHR
CreateSemaphore DestroySemaphore WaitSemaphores GetSemaphoreCounterValue CreateFence DestroyFence WaitForFences ResetFences
CreateCommandPool DestroyCommandPool ResetCommandPool AllocateCommandBuffers BeginCommandBuffer EndCommandBuffer
AllocateMemory FreeMemory MapMemory CreateBuffer DestroyBuffer GetBufferMemoryRequirements BindBufferMemory
GetBufferDeviceAddress CreateImage DestroyImage GetImageMemoryRequirements BindImageMemory CreateImageView DestroyImageView
CreateSampler DestroySampler CreateShaderModule DestroyShaderModule CreateDescriptorSetLayout DestroyDescriptorSetLayout
CreateDescriptorPool DestroyDescriptorPool AllocateDescriptorSets UpdateDescriptorSets CreatePipelineLayout
DestroyPipelineLayout CreatePipelineCache DestroyPipelineCache GetPipelineCacheData CreateGraphicsPipelines
CreateComputePipelines DestroyPipeline CreateQueryPool DestroyQueryPool GetQueryPoolResults ResetQueryPool
CmdBindPipeline CmdBindDescriptorSets CmdPushConstants CmdDispatch CmdDispatchIndirect CmdPipelineBarrier2
CmdBeginRendering CmdEndRendering CmdSetViewport CmdSetScissor CmdSetCullMode CmdSetDepthTestEnable CmdSetDepthWriteEnable
CmdSetDepthCompareOp CmdSetDepthBias CmdDraw CmdDrawIndexed CmdDrawIndirect CmdDrawIndirectCount CmdDrawIndexedIndirectCount
CmdBindIndexBuffer CmdCopyBuffer CmdCopyBufferToImage CmdCopyImageToBuffer CmdCopyImage CmdBlitImage CmdFillBuffer
CmdUpdateBuffer CmdClearColorImage CmdWriteTimestamp2 CmdDrawMeshTasksEXT CmdDrawMeshTasksIndirectEXT
CmdDrawMeshTasksIndirectCountEXT CmdBeginDebugUtilsLabelEXT CmdEndDebugUtilsLabelEXT SetDebugUtilsObjectNameEXT
CreateAccelerationStructureKHR DestroyAccelerationStructureKHR GetAccelerationStructureBuildSizesKHR
CmdBuildAccelerationStructuresKHR GetAccelerationStructureDeviceAddressKHR'''.split()
GLOBAL = 'CreateInstance GetInstanceProcAddr EnumerateInstanceLayerProperties EnumerateInstanceExtensionProperties'.split()
STRUCTS = '''PhysicalDeviceFeatures2 PhysicalDeviceVulkan11Features PhysicalDeviceVulkan12Features PhysicalDeviceVulkan13Features
PhysicalDeviceMeshShaderFeaturesEXT PhysicalDeviceMeshShaderPropertiesEXT PhysicalDeviceRayQueryFeaturesKHR
PhysicalDeviceAccelerationStructureFeaturesKHR PhysicalDeviceAccelerationStructurePropertiesKHR
PhysicalDeviceShaderImageAtomicInt64FeaturesEXT PhysicalDeviceVulkan11Properties PhysicalDeviceVulkan12Properties
PhysicalDeviceVulkan13Properties PipelineRenderingCreateInfo DescriptorSetLayoutBindingFlagsCreateInfo SemaphoreTypeCreateInfo
MemoryAllocateFlagsInfo MemoryDedicatedAllocateInfo SamplerReductionModeCreateInfo DebugUtilsMessengerCreateInfoEXT
DebugUtilsMessengerCallbackDataEXT SpecializationInfo PipelineShaderStageRequiredSubgroupSizeCreateInfo
WriteDescriptorSetAccelerationStructureKHR AccelerationStructureGeometryTrianglesDataKHR
AccelerationStructureGeometryInstancesDataKHR DrawIndirectCommand DrawIndexedIndirectCommand DispatchIndirectCommand
DrawMeshTasksIndirectCommandEXT BufferDeviceAddressInfo ValidationFeaturesEXT'''.split()
CONSTANTS = {'QUEUE_FAMILY_IGNORED': 'u32 = !0', 'WHOLE_SIZE': 'u64 = !0', 'REMAINING_MIP_LEVELS': 'u32 = !0',
             'REMAINING_ARRAY_LAYERS': 'u32 = !0', 'NULL': 'u64 = 0'}
root = ET.parse(REG).getroot()
vulkan = lambda e: 'vulkan' in e.get('api', 'vulkan').split(',')
types, commands, enums, limits, aliases = {}, {}, {}, {}, {}
for t in root.find('types'):
    n = t.get('name') or t.findtext('name')
    if vulkan(t) and n not in types: types[n] = t
for c in root.find('commands'):
    if not vulkan(c): continue
    if c.get('alias'): commands[c.get('name')] = c.get('alias')
    else: commands[c.findtext('proto/name')] = c
for e in root.findall('enums'):
    if e.get('type') in ('enum', 'bitmask'):
        enums[e.get('name')] = [v for v in e.findall('enum') if vulkan(v)]
    else:
        for v in e.findall('enum'): limits[v.get('name')] = v.get('value')
def extend(parent, number):
    for v in parent.iter('enum'):
        if not vulkan(v): continue
        if v.get('extends') in enums:
            if v.get('offset'):
                n = 1000000000 + (int(v.get('extnumber', number or 0)) - 1) * 1000 + int(v.get('offset'))
                v.set('value', ('-' if v.get('dir') else '') + str(n))
            enums[v.get('extends')].append(v)
for f in root.findall('feature'):
    if vulkan(f): extend(f, None)
for x in root.find('extensions'):
    if 'vulkan' in x.get('supported', ''): extend(x, x.get('number'))
SIMPLE = {'void': 'c_void', 'char': 'c_char', 'float': 'f32', 'double': 'f64', 'int8_t': 'i8', 'uint8_t': 'u8', 'int16_t': 'i16',
          'uint16_t': 'u16', 'uint32_t': 'u32', 'uint64_t': 'u64', 'int32_t': 'i32', 'int64_t': 'i64', 'size_t': 'usize', 'int': 'i32'}
UNIONS = {'ClearColorValue': '[u32; 4]', 'ClearValue': '[u32; 4]', 'DeviceOrHostAddressKHR': 'u64', 'DeviceOrHostAddressConstKHR': 'u64',
          'AccelerationStructureGeometryDataKHR': '[u64; 8]', 'PerformanceCounterResultKHR': 'u64'}
wanted, order, used_enums = set(), [], []
snake = lambda n: re.sub(r'(?<=[a-z0-9])(?=[A-Z])|(?<=[A-Z])(?=[A-Z][a-z])', '_', n).lower()
def name(ctype):
    if ctype in SIMPLE: return SIMPLE[ctype]
    if ctype.startswith('PFN_'): return '*const c_void'
    if not ctype.startswith('Vk'): return 'c_void'
    short = ctype[2:]
    if short in UNIONS: return UNIONS[short]
    t = types.get(ctype)
    if t is None: return 'c_void'
    if t.get('alias'): return name(t.get('alias'))
    kind = t.get('category')
    if kind == 'handle': return 'u64' if 'NON_DISPATCHABLE' in ''.join(t.itertext()) else '*mut c_void'
    if kind == 'enum':
        note(ctype); return 'i32'
    if kind == 'bitmask':
        bits = t.get('requires') or t.get('bitvalues')
        if bits: note(bits)
        return 'u64' if 'Flags64' in ''.join(t.itertext()) else 'u32'
    if kind == 'basetype': return {'VkBool32': 'u32', 'VkFlags': 'u32', 'VkFlags64': 'u64'}.get(ctype, 'u64')
    if kind == 'struct':
        want(short); return short
    return 'c_void'
def note(e):
    if e in enums and e not in used_enums: used_enums.append(e)
def member(m):
    """(name, type), or None if it isn't Vulkan's."""
    if not vulkan(m): return None
    text = ''.join(x for x in ([m.text or ''] + [y for c in m if c.tag != 'comment' for y in (c.text or '', c.tail or '')]))
    base = name(m.findtext('type')); n = m.findtext('name'); tail = text[text.rindex(n) + len(n):]
    for size in reversed(re.findall(r'\[(\w+)\]', tail)):
        base = f'[{base}; {limits.get(size, size)}]'
    stars = text.count('*')
    if base == '*const c_void' and m.findtext('type').startswith('PFN_'): stars = 0
    if stars:
        first = '*const ' if text.strip().startswith('const') or text.strip().startswith('struct') and 'const' in text else '*mut '
        base = first + base
        if stars == 2: base = '*const ' + base
    bits = re.search(r':(\d+)', tail)
    return n, base, int(bits[1]) if bits else 0
def want(short):
    if short in wanted: return
    wanted.add(short)
    order.append((short, [x for x in map(member, types['Vk' + short].findall('member')) if x], types['Vk' + short]))
def rust_name(n):
    if n == 'sType': return 's_type'
    if n == 'ppGeometries': return 'geometry_pointers'
    s = snake(re.sub(r'^(pp|p|s|pfn)(?=[A-Z][a-z])', '', n)); return {'type': 'kind', 'ref': 'reference'}.get(s, s)
def signature(c):
    c = commands['vk' + c]
    if isinstance(c, str): c = commands[c]
    out = c.findtext('proto/type'); params = [member(p) for p in c.findall('param') if vulkan(p)]
    params = [(n, '*const [f32; 4]' if t.startswith('[') else t) for n, t, _ in params]
    result = '' if out == 'void' else ' -> ' + ('*const c_void' if out.startswith('PFN') else name(out))
    return params, result
for s in STRUCTS: want(s)
def table(title, names, comment):
    rows = [(n, *signature(n)) for n in names]
    s = f'/// {comment}\n#[derive(Clone, Copy)]\npub struct {title} {{\n'
    for n, p, r in rows: s += f'    pub {snake(n)}: extern "C" fn({", ".join(t for _, t in p)}){r},\n'
    s += f'}}\n\nimpl {title} {{\n    /// Missing commands become `missing`, which stops the program when called.\n'
    s += '    pub fn load(mut find: impl FnMut(&str) -> *const c_void) -> Self {\n        unsafe {\n            Self {\n'
    for n, p, r in rows:
        s += f'                {snake(n)}: std::mem::transmute::<*const c_void, extern "C" fn({", ".join("_" for _ in p)}){r}>(or_missing(find("vk{n}"))),\n'
    return s + '            }\n        }\n    }\n}\n'
tables = table('InstanceTable', INSTANCE, 'Commands of an instance.') + '\n' + table('DeviceTable', DEVICE, 'Commands of a device.')
glob = '#[cfg_attr(not(feature = "rattle"), link(name = "vulkan"))]\nunsafe extern "C" {\n'
for n in GLOBAL:
    p, r = signature(n); glob += f'    pub fn vk{n}({", ".join(rust_name(a) + ": " + t for a, t in p)}){r};\n'
glob += '}\n'
o = ['//! Vulkan, generated by `scripts/vkgen.py` from the registry. Do not edit.',
     '//! Unions are arrays of words. Handles are `u64`, or pointers for the four dispatchable ones.',
     '#![allow(non_snake_case, non_upper_case_globals, clippy::all)]', 'use std::ffi::{c_char, c_void};', '']
o += [f'pub const {k}: {v};' for k, v in CONSTANTS.items()] + ['']
o += ['extern "C" fn missing() {', '    panic!("this Vulkan command is not available on this device");', '}', '',
      'fn or_missing(f: *const c_void) -> *const c_void {', '    if f.is_null() { unsafe { std::mem::transmute::<extern "C" fn(), *const c_void>(missing) } } else { f }', '}', '']
stypes = {v.get('name'): v.get('value') for v in enums['VkStructureType'] if v.get('value')}
for short, members, t in order:
    o.append('#[repr(C)]\n#[derive(Clone, Copy)]\npub struct ' + short + ' {')
    packed, k = [], 0
    for n, ty, bits in members:
        if bits:
            k += bits
            if k <= 32 and k == bits: packed.append((rust_name(n) + '_bits', 'u32'))
            if k == 32: k = 0
        else: packed.append((rust_name(n), ty))
    for n, ty in packed: o.append(f'    pub {n}: {ty},')
    o.append('}\n')
    st = next((m.get('values') for m in t.findall('member') if m.findtext('name') == 'sType' and m.get('values')), None)
    o.append(f'impl Default for {short} {{\n    fn default() -> Self {{')
    if st:
        if st not in stypes:
            a = next(v.get('alias') for v in enums['VkStructureType'] if v.get('name') == st); stypes[st] = stypes[a]
        o.append(f'        let mut all: Self = unsafe {{ std::mem::zeroed() }};\n        all.{rust_name("sType")} = {stypes[st]};\n        all')
    else: o.append('        unsafe { std::mem::zeroed() }')
    o.append('    }\n}\n')
o += [glob, tables]
seen = set()
for e in used_enums:
    if e == 'VkStructureType': continue
    wide = types[e].get('bitvalues') or any(int(v.get('bitpos') or 0) > 31 for v in enums[e]) or e.endswith('2')
    wide = any(int(v.get('bitpos') or 0) > 31 for v in enums[e]) or e in ('VkPipelineStageFlagBits2', 'VkAccessFlagBits2')
    kind = 'i32' if not e.endswith('Bits') and 'FlagBits' not in e else ('u64' if wide else 'u32')
    values = {v.get('name'): v for v in enums[e]}
    rows = []
    for n, v in values.items():
        w = v
        while w is not None and w.get('alias'): w = values.get(w.get('alias'))
        if w is None or n in seen or re.search(r'_(NV|QCOM|HUAWEI|ARM|AMD|AMDX|INTEL|IMG|NN|GOOGLE|FUCHSIA|QNX|OHOS|VALVE|SEC|NVX|MESA|EXT)$', n) and not re.search(r'MESH|TASK|DEBUG|VALIDATION', n): continue
        if v.get('alias'): continue
        seen.add(n)
        rows.append(f'pub const {n[3:]}: {kind} = ' + (f'1 << {w.get("bitpos")}' if w.get('bitpos') else w.get('value')) + ';')
    if rows: o += [f'// {e}'] + rows + ['']
# Ask the C compiler how large each struct is, so that a test can compare.
import subprocess, tempfile, os
with tempfile.TemporaryDirectory() as d:
    c = '#include <vulkan/vulkan_core.h>\n#include <stdio.h>\nint main(){\n'
    c += ''.join(f'printf("%zu\\n", sizeof(Vk{s}));\n' for s, _, _ in order) + '}'
    open(d + '/a.c', 'w').write(c); subprocess.run(['cc', d + '/a.c', '-o', d + '/a'], check=True)
    sizes = subprocess.run([d + '/a'], capture_output=True, text=True, check=True).stdout.split()
o += ['#[cfg(test)]', 'mod tests {', '    use super::*;', '', '    #[test]', '    fn sizes_match_the_c_headers() {',
      '        let all = ['] + [f'            ("{s}", std::mem::size_of::<{s}>(), {n}),' for (s, _, _), n in zip(order, sizes)]
o += ['        ];', '        for (name, ours, theirs) in all {', '            assert_eq!(ours, theirs, "{name}");', '        }', '    }', '}', '']
open('crates/aero-gpu/src/vk.rs', 'w').write('\n'.join(o))
print(len(order), 'structs', len(INSTANCE) + len(DEVICE), 'commands')
