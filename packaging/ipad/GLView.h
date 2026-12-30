// The system ES driver needs a persistent, nonzero default framebuffer.
// Resize its attachments in place so miniquad can keep the same binding.
#import <OpenGLES/ES3/gl.h>
#import <OpenGLES/EAGL.h>
#import <QuartzCore/CAEAGLLayer.h>
#include <dlfcn.h>

static BOOL useAngle;
static EAGLContext *esContext;
void *ipad_gl_proc(const char *name) {
    static void *gles;
    if (!gles) gles = dlopen("/System/Library/Frameworks/OpenGLES.framework/OpenGLES", RTLD_NOW | RTLD_LOCAL | RTLD_FIRST);
    return gles ? dlsym(gles, name) : NULL;
}

@interface RailGLView : UIView
- (void)drawFrame;
@end

@implementation RailGLView {
    GLuint _frame, _color, _depth;
    CGSize _size;
}

+ (Class)layerClass { return useAngle ? CAMetalLayer.class : CAEAGLLayer.class; }

- (BOOL)prepareES:(CGSize)size {
    if (![EAGLContext setCurrentContext:esContext]) return NO;
    if (!_frame) {
        glGenFramebuffers(1, &_frame);
        glGenRenderbuffers(1, &_color);
        glGenRenderbuffers(1, &_depth);
    }
    glBindFramebuffer(GL_FRAMEBUFFER, _frame);
    if (!CGSizeEqualToSize(size, _size)) {
        glBindRenderbuffer(GL_RENDERBUFFER, _color);
        if (![esContext renderbufferStorage:GL_RENDERBUFFER fromDrawable:(CAEAGLLayer *)self.layer]) return NO;
        glFramebufferRenderbuffer(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_RENDERBUFFER, _color);
        GLint w, h;
        glGetRenderbufferParameteriv(GL_RENDERBUFFER, GL_RENDERBUFFER_WIDTH, &w);
        glGetRenderbufferParameteriv(GL_RENDERBUFFER, GL_RENDERBUFFER_HEIGHT, &h);
        glBindRenderbuffer(GL_RENDERBUFFER, _depth);
        glRenderbufferStorage(GL_RENDERBUFFER, GL_DEPTH24_STENCIL8, w, h);
        glFramebufferRenderbuffer(GL_FRAMEBUFFER, GL_DEPTH_STENCIL_ATTACHMENT, GL_RENDERBUFFER, _depth);
        if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE) return NO;
        _size = size;
    }
    return YES;
}

- (void)drawFrame {
    CGFloat scale = self.contentScaleFactor;
    CGSize points = self.bounds.size;
    CGSize size = CGSizeMake(round(points.width * scale), round(points.height * scale));
    if (size.width <= 0 || size.height <= 0) return;
    if (useAngle) {
        CAMetalLayer *layer = (CAMetalLayer *)self.layer;
        if (!CGSizeEqualToSize(layer.drawableSize, size)) layer.drawableSize = size;
    } else if (![self prepareES:size]) {
        return;
    }
    ipad_frame(useAngle ? (__bridge void *)self.layer : NULL, (int)size.width, (int)size.height, scale);
    if (!useAngle) {
        glBindRenderbuffer(GL_RENDERBUFFER, _color);
        [esContext presentRenderbuffer:GL_RENDERBUFFER];
    }
}
@end
