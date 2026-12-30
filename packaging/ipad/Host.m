#import <UIKit/UIKit.h>
#import <MetalKit/MetalKit.h>
#import <QuartzCore/CAMetalLayer.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

#import <stdatomic.h>

static atomic_uint suspensions;
unsigned ipad_suspensions(void) { return atomic_load(&suspensions); }

// Explicit user actions only. Keep invitations local to this device and short-lived.
void ipad_copy_invite(const char *value) {
    NSString *text = [NSString stringWithUTF8String:value];
    [UIPasteboard.generalPasteboard setItems:@[@{UTTypeUTF8PlainText.identifier: text}]
        options:@{UIPasteboardOptionLocalOnly: @YES, UIPasteboardOptionExpirationDate: [NSDate dateWithTimeIntervalSinceNow:600]}];
}
void ipad_read_invite(char *buffer, size_t size) {
    NSString *text = UIPasteboard.generalPasteboard.string;
    if (![text getCString:buffer maxLength:size encoding:NSUTF8StringEncoding]) buffer[0] = 0;
}

extern uint64_t ipad_take_asset_reads(void);
extern bool ipad_valid(const char *);
extern void ipad_frame(void *, int, int, float);
extern void ipad_touch(uint64_t, int, float, float);

// Optional on-device A/B test. Use actual presentation times, since display
// link callbacks include frames the compositor may not have shown.
@interface RailView : MTKView
@property(nonatomic, strong) NSMutableArray<NSNumber *> *times;
@property(nonatomic, weak) CADisplayLink *clock;
@property(nonatomic) NSUInteger warmup;
@property(nonatomic) BOOL measuringPeak;
@property(nonatomic, strong) NSMutableArray<NSMutableDictionary *> *trace;
@property(nonatomic, strong) NSMutableDictionary *currentSample;
@end
@implementation RailView
- (void)matchScreen {
    NSInteger peak = self.window.windowScene.screen.maximumFramesPerSecond;
    if (peak <= 0) return;
    NSInteger rate = self.times && !self.measuringPeak ? MIN(60, peak) : peak;
    self.clock.preferredFrameRateRange = CAFrameRateRangeMake(rate, rate, rate);
    self.preferredFramesPerSecond = rate;
}
- (void)sample:(CFTimeInterval)time {
    if (!self.times || time <= 0) return;
    if (self.warmup) {
        self.warmup--;
        return;
    }
    [self.times addObject:@(time)];
    if (self.times.count < 361) return;
    NSString *name = self.measuringPeak ? @"peak.json" : @"baseline.json";
    NSURL *dir = [NSFileManager.defaultManager URLsForDirectory:NSCachesDirectory inDomains:NSUserDomainMask].firstObject;
    NSDictionary *record = @{@"fps": @(self.preferredFramesPerSecond),
                             @"width": @(self.drawableSize.width), @"height": @(self.drawableSize.height),
                             @"presented": self.times};
    NSData *json = [NSJSONSerialization dataWithJSONObject:record options:0 error:nil];
    [json writeToURL:[dir URLByAppendingPathComponent:name] atomically:YES];
    if (self.measuringPeak) {
        self.times = nil;
    } else {
        self.measuringPeak = YES;
        self.warmup = 90;
        self.times = [NSMutableArray array];
        [self matchScreen];
    }
}
#if !TARGET_OS_SIMULATOR
// Only touch sample dictionaries on the main thread. GPU completion and
// display presentation can arrive in either order, several frames later.
- (void)finishTraceIfReady {
    if (self.trace.count != 720) return;
    for (NSDictionary *row in self.trace) {
        if (!row[@"gpuEnd"] || !row[@"presented"]) return;
    }
    NSArray *rows = self.trace;
    self.trace = nil;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
        NSURL *dir = [NSFileManager.defaultManager URLsForDirectory:NSCachesDirectory inDomains:NSUserDomainMask].firstObject;
        NSData *json = [NSJSONSerialization dataWithJSONObject:rows options:0 error:nil];
        [json writeToURL:[dir URLByAppendingPathComponent:@"frames.json"] atomically:YES];
    });
}
- (void)traceCommands:(id<MTLCommandBuffer>)commands passes:(uint64_t)passes uploads:(uint64_t)bytes {
    NSMutableDictionary *row = self.currentSample;
    if (!row) return;
    row[@"passes"] = @(passes);
    row[@"uploadBytes"] = @(bytes);
    row[@"submit"] = @(CACurrentMediaTime());
    [commands addCompletedHandler:^(id<MTLCommandBuffer> buffer) {
        double start = buffer.GPUStartTime, end = buffer.GPUEndTime;
        dispatch_async(dispatch_get_main_queue(), ^{
            row[@"gpuStart"] = @(start);
            row[@"gpuEnd"] = @(end);
            [self finishTraceIfReady];
        });
    }];
}
#endif
- (void)drawRect:(CGRect)rect {
    double start = self.trace ? CACurrentMediaTime() : 0;
    id<CAMetalDrawable> drawable = self.currentDrawable;
    if (!drawable) return;
#if !TARGET_OS_SIMULATOR
    if (self.trace && self.trace.count < 720 && self.accessibilityIdentifier) {
        ipad_take_asset_reads();
        NSMutableDictionary *row = [@{@"start": @(start), @"drawable": @(CACurrentMediaTime())} mutableCopy];
        self.currentSample = row;
        [self.trace addObject:row];
        [drawable addPresentedHandler:^(id<MTLDrawable> frame) {
            double presented = frame.presentedTime;
            dispatch_async(dispatch_get_main_queue(), ^{
                row[@"presented"] = @(presented);
                [self finishTraceIfReady];
            });
        }];
    }
    if (self.times && self.accessibilityIdentifier) {
        [drawable addPresentedHandler:^(id<MTLDrawable> frame) {
            CFTimeInterval time = frame.presentedTime;
            dispatch_async(dispatch_get_main_queue(), ^{ [self sample:time]; });
        }];
    }
#endif
    CGSize size = self.drawableSize;
    ipad_frame((__bridge void *)self, (int)size.width, (int)size.height, self.contentScaleFactor);
    if (self.currentSample) {
        self.currentSample[@"end"] = @(CACurrentMediaTime());
        self.currentSample[@"reads"] = @(ipad_take_asset_reads());
        self.currentSample = nil;
    }
}
- (void)forward:(NSSet<UITouch *> *)changed {
    for (UITouch *t in changed) {
        CGPoint p = [t locationInView:self];
        ipad_touch((uintptr_t)(__bridge void *)t, (int)t.phase,
                   p.x * self.contentScaleFactor, p.y * self.contentScaleFactor);
    }
}
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event { [self forward:touches]; }
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event { [self forward:touches]; }
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event { [self forward:touches]; }
- (void)touchesCancelled:(NSSet *)touches withEvent:(UIEvent *)event { [self forward:touches]; }
@end

// A scene may reconnect in the same process. The renderer still owns the original layer.
static RailView *activeView;

void ipad_status(const char *value) {
    activeView.accessibilityValue = [NSString stringWithUTF8String:value];
    activeView.accessibilityIdentifier = @"railroad";
}

@interface RailScene : UIResponder <UIWindowSceneDelegate, UIDocumentPickerDelegate>
@property(nonatomic, strong) UIButton *importButton;
@property(nonatomic, strong) NSURL *data;
@property(nonatomic, strong) UIWindow *window;
@property(nonatomic, strong) CADisplayLink *display;
@property(nonatomic, strong) RailView *game;
@end

@implementation RailScene
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session options:(UISceneConnectionOptions *)options {
    self.window = [[UIWindow alloc] initWithWindowScene:(UIWindowScene *)scene];
    UIViewController *root = [UIViewController new];
    self.window.rootViewController = root;
    self.game = activeView ?: [[RailView alloc] initWithFrame:CGRectZero device:MTLCreateSystemDefaultDevice()];
    self.game.paused = YES;
    self.game.enableSetNeedsDisplay = NO;
    self.game.depthStencilPixelFormat = MTLPixelFormatDepth32Float_Stencil8;
    self.game.framebufferOnly = NO;
    activeView = self.game;
    self.game.isAccessibilityElement = YES;
    self.game.accessibilityLabel = @"Railroad map";
    self.game.multipleTouchEnabled = YES;
    self.game.translatesAutoresizingMaskIntoConstraints = NO;
    [root.view addSubview:self.game];
    UILayoutGuide *safe = root.view.safeAreaLayoutGuide;
    [NSLayoutConstraint activateConstraints:@[
        [self.game.topAnchor constraintEqualToAnchor:safe.topAnchor],
        [self.game.bottomAnchor constraintEqualToAnchor:safe.bottomAnchor],
        [self.game.leadingAnchor constraintEqualToAnchor:safe.leadingAnchor],
        [self.game.trailingAnchor constraintEqualToAnchor:safe.trailingAnchor]
    ]];
    [self.window makeKeyAndVisible];
    NSURL *documents = [NSFileManager.defaultManager URLsForDirectory:NSDocumentDirectory inDomains:NSUserDomainMask].firstObject;
    self.data = [documents URLByAppendingPathComponent:@"SMRailroadsData" isDirectory:YES];
    if (![NSProcessInfo.processInfo.arguments containsObject:@"--metal-smoke"] && !ipad_valid(self.data.fileSystemRepresentation)) {
        root.view.backgroundColor = UIColor.systemBackgroundColor;
        self.importButton = [UIButton buttonWithConfiguration:UIButtonConfiguration.filledButtonConfiguration primaryAction:nil];
        [self.importButton setTitle:@"Import game data from Files" forState:UIControlStateNormal];
        [self.importButton addTarget:self action:@selector(chooseFolder) forControlEvents:UIControlEventTouchUpInside];
        self.importButton.translatesAutoresizingMaskIntoConstraints = NO;
        [root.view addSubview:self.importButton];
        [NSLayoutConstraint activateConstraints:@[
            [self.importButton.centerXAnchor constraintEqualToAnchor:safe.centerXAnchor],
            [self.importButton.centerYAnchor constraintEqualToAnchor:safe.centerYAnchor],
            [self.importButton.heightAnchor constraintGreaterThanOrEqualToConstant:52]
        ]];
    }
    self.display = [CADisplayLink displayLinkWithTarget:self selector:@selector(draw:)];
    self.display.paused = YES;
    self.game.clock = self.display;
#if !TARGET_OS_SIMULATOR
    if ([NSProcessInfo.processInfo.environment[@"SMR_FRAME_TRACE"] isEqualToString:@"1"]) {
        self.game.trace = [NSMutableArray arrayWithCapacity:720];
    } else if ([NSProcessInfo.processInfo.environment[@"SMR_REFRESH_TEST"] isEqualToString:@"1"]) {
        self.game.times = [NSMutableArray array];
        self.game.warmup = 90;
    }
#endif
    [self.game matchScreen];
    [self.display addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
}
- (void)chooseFolder {
    UIDocumentPickerViewController *picker = [[UIDocumentPickerViewController alloc]
        initForOpeningContentTypes:@[UTTypeFolder] asCopy:NO];
    picker.delegate = self;
    [self.window.rootViewController presentViewController:picker animated:YES completion:nil];
}

- (void)documentPicker:(UIDocumentPickerViewController *)controller didPickDocumentsAtURLs:(NSArray<NSURL *> *)urls {
    NSURL *source = urls.firstObject;
    if (!source) return;
    self.importButton.enabled = NO;
    [self.importButton setTitle:@"Checking and copying game data…" forState:UIControlStateNormal];
    NSURL *dest = self.data;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        BOOL scoped = [source startAccessingSecurityScopedResource];
        NSFileManager *fm = NSFileManager.defaultManager;
        NSURL *stage = [fm.temporaryDirectory URLByAppendingPathComponent:NSUUID.UUID.UUIDString];
        __block NSError *error = nil;
        __block BOOL imported = NO;
        NSFileCoordinator *coordinator = [[NSFileCoordinator alloc] initWithFilePresenter:nil];
        [coordinator coordinateReadingItemAtURL:source options:0 error:&error byAccessor:^(NSURL *folder) {
            if (!ipad_valid(folder.fileSystemRepresentation)) return;
            if (![fm copyItemAtURL:folder toURL:stage error:&error] || !ipad_valid(stage.fileSystemRepresentation)) return;
            // Keep an incomplete manual import recoverable in Files.
            if ([fm fileExistsAtPath:dest.path]) {
                if (ipad_valid(dest.fileSystemRepresentation)) return;
                NSString *name = [@"Incomplete-" stringByAppendingString:NSUUID.UUID.UUIDString];
                NSURL *backup = [dest.URLByDeletingLastPathComponent URLByAppendingPathComponent:name];
                if (![fm moveItemAtURL:dest toURL:backup error:&error]) return;
            }
            imported = [fm moveItemAtURL:stage toURL:dest error:&error];
        }];
        if (scoped) [source stopAccessingSecurityScopedResource];
        if (!imported) [fm removeItemAtURL:stage error:NULL];
        dispatch_async(dispatch_get_main_queue(), ^{
            if (imported) {
                [self.importButton removeFromSuperview];
                self.importButton = nil;
                self.display.paused = self.window.windowScene.activationState != UISceneActivationStateForegroundActive;
            } else {
                self.importButton.enabled = YES;
                [self.importButton setTitle:@"Retry import" forState:UIControlStateNormal];
                NSString *message = error.localizedDescription ?: @"Select the SMRailroadsData folder containing Assets and Resource.";
                UIAlertController *alert = [UIAlertController alertControllerWithTitle:@"Unable to import game data"
                    message:message preferredStyle:UIAlertControllerStyleAlert];
                [alert addAction:[UIAlertAction actionWithTitle:@"OK" style:UIAlertActionStyleDefault handler:nil]];
                [self.window.rootViewController presentViewController:alert animated:YES completion:nil];
            }
        });
    });
}

- (void)draw:(CADisplayLink *)sender {
    [self.game draw];
}
- (void)sceneDidBecomeActive:(UIScene *)scene {
    [self.game matchScreen];
    self.display.paused = self.importButton != nil;
}
- (void)sceneWillResignActive:(UIScene *)scene { atomic_fetch_add(&suspensions, 1); self.display.paused = YES; ipad_touch(0, 4, 0, 0); }
- (void)sceneDidDisconnect:(UIScene *)scene { [self.display invalidate]; [self.game removeFromSuperview]; }
@end

@interface RailApplication : UIResponder <UIApplicationDelegate>
@end
@implementation RailApplication
@end

void ipad_main(void) {
    @autoreleasepool {
        UIApplicationMain(0, NULL, nil, NSStringFromClass(RailApplication.class));
    }
}
