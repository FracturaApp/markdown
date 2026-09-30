#import <Foundation/Foundation.h>
#import <ReactCommon/RCTTurboModule.h>

/** Hands React Native the C++ module; named in package.json `codegenConfig.ios.modulesProvider`. */
@interface FracturaMarkdownProvider : NSObject <RCTModuleProvider>
@end
