#import <UIKit/UIKit.h>
#import <MetalKit/MetalKit.h>
#import <QuartzCore/CAMetalLayer.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

extern bool ipad_valid(const char *);
extern void ipad_frame(void *, int, int, float);
extern void ipad_touch(uint64_t, int, float, float);

@interface RailView : MTKView
@end
@implementation RailView
- (void)drawRect:(CGRect)rect {
    if (!self.currentDrawable) return;
    CGSize size = self.drawableSize;
    ipad_frame((__bridge void *)self, (int)size.width, (int)size.height, self.contentScaleFactor);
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
    self.display.preferredFramesPerSecond = 60;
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
- (void)sceneDidBecomeActive:(UIScene *)scene { self.display.paused = self.importButton != nil; }
- (void)sceneWillResignActive:(UIScene *)scene { self.display.paused = YES; ipad_touch(0, 4, 0, 0); }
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
