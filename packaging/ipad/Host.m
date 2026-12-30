#import <UIKit/UIKit.h>
#import <MetalKit/MetalKit.h>
#import <QuartzCore/CAMetalLayer.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

extern uint64_t ipad_take_asset_reads(void);
extern void ipad_presented(double);
extern bool ipad_valid(const char *);
extern void ipad_finish_frame(void);
extern void ipad_frame(void *, int, int, float);
extern void ipad_hover(bool active, float x, float y);
extern void ipad_scroll(float x, float y);
extern void ipad_pinch(float scale, float x, float y);
extern void ipad_touch(uint64_t, int, float, float);

#import "GLView.h"

static BOOL useMetal, useRetina;

// Optional on-device A/B test. Use actual presentation times, since display
// link callbacks include frames the compositor may not have shown.
// Keep each batch alive until both GPU and presentation callbacks arrive.
// The next batch starts immediately, without a gap or a main-thread scan.
@interface RailTrace : NSObject
@property(nonatomic, strong) NSMutableArray<NSMutableDictionary *> *rows;
@property(nonatomic) NSUInteger pending;
@property(nonatomic, copy) NSString *name;
@end
@implementation RailTrace
- (instancetype)initWithCount:(NSUInteger)count name:(NSString *)name {
    if ((self = [super init])) {
        _rows = [NSMutableArray arrayWithCapacity:count];
        _pending = 2 * count;
        _name = name;
    }
    return self;
}
- (void)completed {
    if (--self.pending) return;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
        NSURL *dir = [NSFileManager.defaultManager URLsForDirectory:NSCachesDirectory inDomains:NSUserDomainMask].firstObject;
        NSData *json = [NSJSONSerialization dataWithJSONObject:self.rows options:0 error:nil];
        [json writeToURL:[dir URLByAppendingPathComponent:self.name] atomically:YES];
    });
}
@end

@interface RailView : MTKView
@property(nonatomic, strong) NSMutableArray<NSNumber *> *times;
@property(nonatomic, weak) CADisplayLink *clock;
@property(nonatomic) NSUInteger warmup;
@property(nonatomic) BOOL measuringPeak;
@property(nonatomic) NSUInteger traceLimit;
@property(nonatomic) NSUInteger batches;
@property(nonatomic) NSUInteger batch;
@property(nonatomic, strong) RailTrace *trace;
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
- (void)nextBatch {
    if (self.batch == self.batches) {
        self.trace = nil;
        if (self.batches > 1) UIApplication.sharedApplication.idleTimerDisabled = NO;
        return;
    }
    NSString *name = self.batches == 1 ? @"frames.json" : [NSString stringWithFormat:@"frames-%d-%lu.json",
        NSProcessInfo.processInfo.processIdentifier, (unsigned long)self.batch];
    self.trace = [[RailTrace alloc] initWithCount:self.traceLimit name:name];
    self.batch++;
}
- (void)traceCommands:(id<MTLCommandBuffer>)commands passes:(uint64_t)passes uploads:(uint64_t)bytes {
    NSMutableDictionary *row = self.currentSample;
    if (!row) return;
    RailTrace *trace = self.trace;
    row[@"passes"] = @(passes);
    row[@"uploadBytes"] = @(bytes);
    row[@"submit"] = @(CACurrentMediaTime());
    [commands addCompletedHandler:^(id<MTLCommandBuffer> buffer) {
        double start = buffer.GPUStartTime, end = buffer.GPUEndTime;
        dispatch_async(dispatch_get_main_queue(), ^{
            row[@"gpuStart"] = @(start);
            row[@"gpuEnd"] = @(end);
            [trace completed];
        });
    }];
}
#endif
- (void)drawRect:(CGRect)rect {
    double start = self.trace ? CACurrentMediaTime() : 0;
    id<CAMetalDrawable> drawable = self.currentDrawable;
    if (!drawable) return;
#if !TARGET_OS_SIMULATOR
    if (self.trace && self.accessibilityIdentifier) {
        RailTrace *trace = self.trace;
        ipad_take_asset_reads();
        NSMutableDictionary *row = [@{@"start": @(start), @"drawable": @(CACurrentMediaTime())} mutableCopy];
        if (!trace.rows.count) {
            row[@"pid"] = @(NSProcessInfo.processInfo.processIdentifier);
            row[@"width"] = @(drawable.texture.width);
            row[@"height"] = @(drawable.texture.height);
        }
        if (trace.rows.count % 120 == 0) row[@"thermal"] = @(NSProcessInfo.processInfo.thermalState);
        self.currentSample = row;
        [trace.rows addObject:row];
        [drawable addPresentedHandler:^(id<MTLDrawable> frame) {
            double presented = frame.presentedTime;
            ipad_presented(presented);
            dispatch_async(dispatch_get_main_queue(), ^{
                row[@"presented"] = @(presented);
                [trace completed];
            });
        }];
    }
    if (self.times && self.accessibilityIdentifier) {
        [drawable addPresentedHandler:^(id<MTLDrawable> frame) {
            CFTimeInterval time = frame.presentedTime;
            dispatch_async(dispatch_get_main_queue(), ^{ [self sample:time]; });
        }];
    }
    if (!self.currentSample && self.accessibilityIdentifier) {
        [drawable addPresentedHandler:^(id<MTLDrawable> frame) {
            ipad_presented(frame.presentedTime);
        }];
    }
#endif
    CGSize size = self.drawableSize;
    ipad_frame((__bridge void *)self, (int)size.width, (int)size.height, self.contentScaleFactor);
    if (self.currentSample) {
        self.currentSample[@"end"] = @(CACurrentMediaTime());
        self.currentSample[@"reads"] = @(ipad_take_asset_reads());
        self.currentSample = nil;
#if !TARGET_OS_SIMULATOR
        if (self.trace.rows.count == self.traceLimit) [self nextBatch];
#endif
    }
}
@end

// A scene may reconnect in the same process. The renderer still owns the original layer.
static UIView *activeView;

void ipad_status(const char *value) {
    activeView.accessibilityValue = [NSString stringWithUTF8String:value];
    activeView.accessibilityIdentifier = @"railroad";
}

@interface RailController : UIViewController
- (void)installPointer;
@property(nonatomic, weak) UIView *game;
@end
@implementation RailController
// Indirect gestures have no UITouches. Leave finger and pencil input on
// the existing touch path. A pointer click still arrives as a real touch.
- (void)hover:(UIHoverGestureRecognizer *)gesture {
    CGPoint p = [gesture locationInView:self.game];
    BOOL inside = gesture.state == UIGestureRecognizerStateBegan ||
                  gesture.state == UIGestureRecognizerStateChanged;
    ipad_hover(inside, p.x, p.y);
}
- (void)scroll:(UIPanGestureRecognizer *)gesture {
    if (gesture.state == UIGestureRecognizerStateCancelled) return;
    CGPoint delta = [gesture translationInView:self.game];
    [gesture setTranslation:CGPointZero inView:self.game];
    ipad_scroll(delta.x, delta.y);
}
- (void)pinch:(UIPinchGestureRecognizer *)gesture {
    if (gesture.state == UIGestureRecognizerStateCancelled) return;
    CGPoint p = [gesture locationInView:self.game];
    ipad_pinch(gesture.scale, p.x, p.y);
    gesture.scale = 1;
}
- (void)installPointer {
    UIHoverGestureRecognizer *hover = [[UIHoverGestureRecognizer alloc] initWithTarget:self action:@selector(hover:)];
    UIPanGestureRecognizer *scroll = [[UIPanGestureRecognizer alloc] initWithTarget:self action:@selector(scroll:)];
    scroll.allowedScrollTypesMask = UIScrollTypeMaskContinuous;
    scroll.allowedTouchTypes = @[];
    UIPinchGestureRecognizer *pinch = [[UIPinchGestureRecognizer alloc] initWithTarget:self action:@selector(pinch:)];
    pinch.allowedTouchTypes = @[];
    NSString *name = @"RailroadsPointer";
    for (UIGestureRecognizer *g in self.game.gestureRecognizers.copy) {
        if ([g.name isEqualToString:name]) [self.game removeGestureRecognizer:g];
    }
    for (UIGestureRecognizer *g in @[hover, scroll, pinch]) {
        g.name = name;
        g.cancelsTouchesInView = NO;
        [self.game addGestureRecognizer:g];
    }
}
- (void)forward:(NSSet<UITouch *> *)changed {
    for (UITouch *t in changed) {
        if (t.view != self.game) continue;
        CGPoint p = [t locationInView:self.game];
        if (t.phase == UITouchPhaseBegan && t.type != UITouchTypeIndirectPointer) {
            ipad_hover(false, 0, 0);
        }
        ipad_touch((uintptr_t)(__bridge void *)t, (int)t.phase,
                   p.x * self.game.contentScaleFactor, p.y * self.game.contentScaleFactor);
    }
}
- (void)touchesBegan:(NSSet *)touches withEvent:(UIEvent *)event { [self forward:touches]; }
- (void)touchesMoved:(NSSet *)touches withEvent:(UIEvent *)event { [self forward:touches]; }
- (void)touchesEnded:(NSSet *)touches withEvent:(UIEvent *)event { [self forward:touches]; }
- (void)touchesCancelled:(NSSet *)touches withEvent:(UIEvent *)event { [self forward:touches]; }
@end

@interface RailScene : UIResponder <UIWindowSceneDelegate, UIDocumentPickerDelegate>
@property(nonatomic, strong) UIButton *importButton;
@property(nonatomic, strong) NSURL *data;
@property(nonatomic, strong) UIWindow *window;
@property(nonatomic, strong) CADisplayLink *display;
@property(nonatomic, strong) UIView *game;
@end

@implementation RailScene
- (void)installView:(RailController *)root {
    if (activeView) {
        self.game = activeView;
    } else if (useMetal) {
        RailView *view = [[RailView alloc] initWithFrame:CGRectZero device:MTLCreateSystemDefaultDevice()];
        view.paused = YES;
        view.autoResizeDrawable = NO;
        view.enableSetNeedsDisplay = NO;
        view.depthStencilPixelFormat = MTLPixelFormatDepth32Float;
        view.framebufferOnly = NO;
        self.game = view;
    } else {
        self.game = [RailGLView new];
    }
    CGFloat scale = useRetina ? self.window.windowScene.screen.scale : 1.0;
    self.game.contentScaleFactor = scale;
    self.game.layer.contentsScale = scale;
    activeView = self.game;
    root.game = self.game;
    [root installPointer];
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
    if (useMetal) ((RailView *)self.game).clock = self.display;
}

- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session options:(UISceneConnectionOptions *)options {
    self.window = [[UIWindow alloc] initWithWindowScene:(UIWindowScene *)scene];
    RailController *root = [RailController new];
    self.window.rootViewController = root;
    [self installView:root];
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
        UILayoutGuide *safe = root.view.safeAreaLayoutGuide;
        [NSLayoutConstraint activateConstraints:@[
            [self.importButton.centerXAnchor constraintEqualToAnchor:safe.centerXAnchor],
            [self.importButton.centerYAnchor constraintEqualToAnchor:safe.centerYAnchor],
            [self.importButton.heightAnchor constraintGreaterThanOrEqualToConstant:52]
        ]];
    }
    self.display = [CADisplayLink displayLinkWithTarget:self selector:@selector(draw:)];
    self.display.paused = YES;
    RailView *metal = useMetal ? (RailView *)self.game : nil;
    metal.clock = self.display;
#if !TARGET_OS_SIMULATOR
    if (metal && [NSProcessInfo.processInfo.environment[@"SMR_FRAME_TRACE"] isEqualToString:@"1"]) {
        NSInteger count = [NSProcessInfo.processInfo.environment[@"SMR_TRACE_FRAMES"] integerValue];
        metal.traceLimit = count > 0 ? MIN(count, 7200) : 720;
        NSInteger batches = [NSProcessInfo.processInfo.environment[@"SMR_TRACE_BATCHES"] integerValue];
        metal.batches = MAX(1, MIN(batches, 60));
        if (metal.batches > 1) UIApplication.sharedApplication.idleTimerDisabled = YES;
        [metal nextBatch];
    } else if ([NSProcessInfo.processInfo.environment[@"SMR_REFRESH_TEST"] isEqualToString:@"1"]) {
        metal.times = [NSMutableArray array];
        metal.warmup = 90;
    }
#endif
    [self matchScreen];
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
    if (useMetal) {
        RailView *view = (RailView *)self.game;
        CGFloat scale = view.contentScaleFactor;
        CGSize pixels = CGSizeMake(round(view.bounds.size.width * scale), round(view.bounds.size.height * scale));
        if (!CGSizeEqualToSize(view.drawableSize, pixels)) view.drawableSize = pixels;
        [view draw];
    } else [(RailGLView *)self.game drawFrame];
    ipad_finish_frame();
}
- (void)matchScreen {
    if (useMetal) {
        [(RailView *)self.game matchScreen];
    } else {
        float rate = self.window.windowScene.screen.maximumFramesPerSecond;
        if (rate > 0) self.display.preferredFrameRateRange = CAFrameRateRangeMake(rate, rate, rate);
    }
}
- (void)sceneDidBecomeActive:(UIScene *)scene {
    [self matchScreen];
    self.display.paused = self.importButton != nil;
}
- (void)sceneWillResignActive:(UIScene *)scene { self.display.paused = YES; ipad_touch(0, 4, 0, 0); }
- (void)sceneDidDisconnect:(UIScene *)scene { [self.display invalidate]; [self.game removeFromSuperview]; }
@end

@interface RailApplication : UIResponder <UIApplicationDelegate>
@end
@implementation RailApplication
@end

void ipad_replace_view(bool metal, bool angle, bool retina) {
    RailScene *scene = (RailScene *)activeView.window.windowScene.delegate;
    [activeView removeFromSuperview];
    scene.game = nil;
    activeView = nil;
    if (esContext) [EAGLContext setCurrentContext:nil];
    esContext = nil;
    useMetal = metal;
    useAngle = angle;
    useRetina = retina;
    if (!metal && !angle) esContext = [[EAGLContext alloc] initWithAPI:kEAGLRenderingAPIOpenGLES3];
    [scene installView:(RailController *)scene.window.rootViewController];
    [scene.window layoutIfNeeded];
    [scene matchScreen];
}

void ipad_main(bool metal, bool angle, bool retina) {
    @autoreleasepool {
        useMetal = metal;
        useRetina = retina;
        useAngle = angle;
        if (!metal && !angle) {
            esContext = [[EAGLContext alloc] initWithAPI:kEAGLRenderingAPIOpenGLES3];
            if (!esContext) useAngle = YES;
        }
        UIApplicationMain(0, NULL, nil, NSStringFromClass(RailApplication.class));
    }
}
