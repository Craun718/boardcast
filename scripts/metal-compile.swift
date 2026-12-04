// Compile Metal shader sources the way ggml does when the local model starts: from source, by this system's own
// Metal compiler (MTLDevice.makeLibrary), with ggml's macros and the default language version
// (ggml-metal-device.m, ggml_metal_library_init with GGML_METAL_EMBED_LIBRARY). For scripts/check-metal-shaders.sh:
//
//   metal-compile on|off <kind.metal>...
//
// `on` compiles with bfloat, as ggml does on a device that has it; `off` as with GGML_METAL_BF16_DISABLE=1.
// Exits 1 if any did not compile, 3 if there is no Metal device.
import Foundation
import Metal

let args = Array(CommandLine.arguments.dropFirst())
guard let bf16 = args.first, bf16 == "on" || bf16 == "off" else {
    FileHandle.standardError.write("usage: metal-compile on|off <kind.metal>...\n".data(using: .utf8)!)
    exit(64)
}
guard let device = MTLCreateSystemDefaultDevice() else {
    print("no Metal device")
    exit(3)
}
// ggml turns bfloat on only where the device has one of these (has_bfloat).
let hasBfloat = device.supportsFamily(.metal3) || device.supportsFamily(.apple6)
print("device: \(device.name); ggml would use bfloat here: \(hasBfloat); \(ProcessInfo.processInfo.operatingSystemVersionString)")

var failed = 0
for path in args.dropFirst() {
    let kind = URL(fileURLWithPath: path).deletingPathExtension().lastPathComponent
    guard let source = try? String(contentsOfFile: path, encoding: .utf8) else {
        print("\(kind): cannot be read")
        failed += 1
        continue
    }
    let options = MTLCompileOptions()
    var macros: [String: NSObject] = ["GGML_METAL_EMBED_LIBRARY": "1" as NSString]
    if bf16 == "on" {
        macros["GGML_METAL_HAS_BF16"] = "1" as NSString
    }
    options.preprocessorMacros = macros
    let started = Date()
    do {
        _ = try device.makeLibrary(source: source, options: options)
        print(String(format: "%@: compiled in %.2f s", kind, Date().timeIntervalSince(started)))
    } catch {
        failed += 1
        print("\(kind): FAILED\n\(error.localizedDescription)")
    }
}
exit(failed == 0 ? 0 : 1)
