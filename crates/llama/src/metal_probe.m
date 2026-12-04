// Compile one Metal shader source the way ggml's Metal backend does when it starts (ggml-metal-device.m,
// ggml_metal_library_init with GGML_METAL_EMBED_LIBRARY): from source, by the system's own compiler, with the same
// preprocessor macros and the default language version. See src/metal.rs for why.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <string.h>

// ggml's own value for MTLGPUFamilyMetal3, which older SDKs do not name.
static const NSInteger alcyo_family_metal3 = 5001;

// 1 when it compiles, or when this device would not use bfloat anyway; 0 when the compiler refuses it, with its
// message in `error` (cut to `error_len`); -1 when there is no Metal device or the source is not UTF-8.
int alcyo_metal_compiles(const char *source, size_t length, int bf16, char *error, size_t error_len) {
    @autoreleasepool {
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (device == nil) {
            return -1;
        }
        // ggml turns bfloat on only for these families (has_bfloat); elsewhere the macro is never set.
        if (bf16 && !([device supportsFamily:(MTLGPUFamily)alcyo_family_metal3] || [device supportsFamily:MTLGPUFamilyApple6])) {
            return 1;
        }
        NSString *text = [[NSString alloc] initWithBytes:source length:length encoding:NSUTF8StringEncoding];
        if (text == nil) {
            return -1;
        }
        NSMutableDictionary *macros = [NSMutableDictionary dictionary];
        if (bf16) {
            [macros setObject:@"1" forKey:@"GGML_METAL_HAS_BF16"];
        }
        [macros setObject:@"1" forKey:@"GGML_METAL_EMBED_LIBRARY"];
        MTLCompileOptions *options = [MTLCompileOptions new];
        options.preprocessorMacros = macros;
        NSError *failure = nil;
        id<MTLLibrary> library = [device newLibraryWithSource:text options:options error:&failure];
        if (library != nil) {
            return 1;
        }
        if (error != NULL && error_len > 0) {
            const char *message = failure != nil ? [[failure localizedDescription] UTF8String] : NULL;
            strncpy(error, message != NULL ? message : "the Metal compiler gave no reason", error_len - 1);
            error[error_len - 1] = '\0';
        }
        return 0;
    }
}
