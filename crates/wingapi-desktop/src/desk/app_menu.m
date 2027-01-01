#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

@interface WingApiAppMenu : NSObject
@end

@implementation WingApiAppMenu
static void (*requestCommand)(NSUInteger);
static NSMenu *fileMenu, *recentMenu, *editMenu, *viewMenu, *windowMenu, *helpMenu;
static NSMutableDictionary<NSNumber *, NSMenuItem *> *items;
static uint8_t lastSection;

+ (BOOL)controlHeld {
    return (NSEvent.modifierFlags & NSEventModifierFlagControl) != 0;
}

+ (BOOL)openTerminal:(const char *)path {
    NSWorkspace *workspace = NSWorkspace.sharedWorkspace;
    NSURL *app = nil;
    if (@available(macOS 12.0, *)) {
        // 只查询 .command 的默认应用，实际交给终端的是目录。
        UTType *type = [UTType typeWithFilenameExtension:@"command"];
        if (type) app = [workspace URLForApplicationToOpenContentType:type];
    }
    if (!app) app = [workspace URLForApplicationWithBundleIdentifier:@"com.apple.Terminal"];
    if (!app) return NO;
    NSURL *dir = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:YES relativeToURL:nil];
    [workspace openURLs:@[dir] withApplicationAtURL:app configuration:NSWorkspaceOpenConfiguration.configuration
        completionHandler:^(__unused NSRunningApplication *running, NSError *error) {
            if (error) dispatch_async(dispatch_get_main_queue(), ^{ [NSApp presentError:error]; });
        }];
    return YES;
}

+ (void)run:(NSMenuItem *)sender {
    requestCommand(sender.tag);
}

+ (NSMenu *)menu:(NSString *)name {
    NSMenu *menu = [[NSMenu alloc] initWithTitle:name];
    [NSApp.mainMenu addItemWithTitle:name action:nil keyEquivalent:@""].submenu = menu;
    return menu;
}

+ (BOOL)validateMenuItem:(NSMenuItem *)item {
    if (item.action == @selector(edit:)) return NSApp.keyWindow.firstResponder != nil;
    return [item.representedObject boolValue] && NSApp.keyWindow != nil && !NSApp.keyWindow.sheetParent;
}

// CPUI 的输入框由窗口视图统一处理。菜单点击也交给同一视图，沿用选区、撤销栈和剪贴板。
+ (void)edit:(NSMenuItem *)sender {
    NSWindow *window = NSApp.keyWindow;
    NSResponder *target = window.firstResponder;
    if ([target isKindOfClass:NSText.class]) {
        [NSApp sendAction:NSSelectorFromString(sender.representedObject) to:nil from:sender];
        return;
    }
    NSEvent *event = NSApp.currentEvent;
    if (event.type == NSEventTypeKeyDown && (event.modifierFlags & NSEventModifierFlagCommand)
        && [event.charactersIgnoringModifiers.lowercaseString isEqualToString:sender.keyEquivalent]) {
        [target keyDown:event];
        return;
    }
    for (NSEventType type = NSEventTypeKeyDown; type <= NSEventTypeKeyUp; type++) {
        NSEvent *key = [NSEvent keyEventWithType:type location:NSZeroPoint
            modifierFlags:type == NSEventTypeKeyDown ? sender.keyEquivalentModifierMask : NSEvent.modifierFlags
            timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:window.windowNumber
            context:nil characters:sender.keyEquivalent charactersIgnoringModifiers:sender.keyEquivalent
            isARepeat:NO keyCode:(unsigned short)sender.tag];
        if (type == NSEventTypeKeyDown) [target keyDown:key];
        else [target keyUp:key];
    }
}

+ (void)editItem:(NSString *)title key:(NSString *)key code:(unsigned short)code action:(SEL)action {
    NSMenuItem *item = [editMenu addItemWithTitle:title action:@selector(edit:) keyEquivalent:key];
    item.target = self;
    item.tag = code;
    item.representedObject = NSStringFromSelector(action);
    if (action == @selector(redo:)) item.keyEquivalentModifierMask |= NSEventModifierFlagShift;
}

+ (BOOL)installForEnglish:(BOOL)en handler:(void (*)(NSUInteger))handler {
    NSMenuItem *root = NSApp.mainMenu.itemArray.firstObject;
    NSMenu *app = root.submenu;
    if (!app) return NO;
    root.title = @"WingApi";
    app.title = @"WingApi";
    requestCommand = handler;
    // 只移除 WingApi 上一次安装的菜单，保留窗口库及系统服务。
    if (fileMenu) {
        for (NSMenu *menu in @[fileMenu, editMenu, viewMenu, windowMenu, helpMenu]) {
            NSInteger index = [NSApp.mainMenu indexOfItemWithSubmenu:menu];
            if (index != -1) [NSApp.mainMenu removeItemAtIndex:index];
        }
    }
    for (NSMenuItem *entry in app.itemArray) {
        if (entry.action == @selector(orderFrontStandardAboutPanel:)) entry.title = en ? @"About WingApi" : @"关于 WingApi";
        if (entry.submenu && entry.submenu == NSApp.servicesMenu) entry.title = en ? @"Services" : @"服务";
        if (entry.action == @selector(hide:)) entry.title = en ? @"Hide WingApi" : @"隐藏 WingApi";
        if (entry.action == @selector(hideOtherApplications:)) entry.title = en ? @"Hide Others" : @"隐藏其他";
        if (entry.action == @selector(unhideAllApplications:)) entry.title = en ? @"Show All" : @"全部显示";
        if (entry.action == @selector(terminate:)) entry.title = en ? @"Quit WingApi" : @"退出 WingApi";
    }
    lastSection = 0;
    NSMenuItem *settings = items[@0];
    if (!settings) {
        NSInteger position = MIN(2, app.numberOfItems);
        settings = [app insertItemWithTitle:@"" action:@selector(run:) keyEquivalent:@"" atIndex:position];
        settings.target = self;
        [app insertItem:NSMenuItem.separatorItem atIndex:position + 1];
    }
    items = [@{@0:settings} mutableCopy];
    fileMenu = [self menu:en ? @"File" : @"文件"];
    recentMenu = [[NSMenu alloc] initWithTitle:en ? @"Open Recent" : @"最近打开的项目"];
    editMenu = [self menu:en ? @"Edit" : @"编辑"];
    viewMenu = [self menu:en ? @"View" : @"显示"];
    windowMenu = [self menu:en ? @"Window" : @"窗口"];
    helpMenu = [self menu:en ? @"Help" : @"帮助"];
    [self editItem:en ? @"Undo" : @"撤销" key:@"z" code:kVK_ANSI_Z action:@selector(undo:)];
    [self editItem:en ? @"Redo" : @"重做" key:@"z" code:kVK_ANSI_Z action:@selector(redo:)];
    [editMenu addItem:NSMenuItem.separatorItem];
    [self editItem:en ? @"Cut" : @"剪切" key:@"x" code:kVK_ANSI_X action:@selector(cut:)];
    [self editItem:en ? @"Copy" : @"复制" key:@"c" code:kVK_ANSI_C action:@selector(copy:)];
    [self editItem:en ? @"Paste" : @"粘贴" key:@"v" code:kVK_ANSI_V action:@selector(paste:)];
    [self editItem:en ? @"Select All" : @"全选" key:@"a" code:kVK_ANSI_A action:@selector(selectAll:)];
    [editMenu addItem:NSMenuItem.separatorItem];
    [windowMenu addItemWithTitle:en ? @"Minimize" : @"最小化" action:@selector(performMiniaturize:) keyEquivalent:@"m"];
    [windowMenu addItemWithTitle:en ? @"Zoom" : @"缩放" action:@selector(performZoom:) keyEquivalent:@""];
    [windowMenu addItem:NSMenuItem.separatorItem];
    return YES;
}

+ (void)finishForEnglish:(BOOL)en {
    [viewMenu addItem:NSMenuItem.separatorItem];
    [viewMenu addItemWithTitle:en ? @"Enter Full Screen" : @"进入全屏" action:@selector(toggleFullScreen:) keyEquivalent:@"f"].keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagControl;
    [windowMenu addItem:NSMenuItem.separatorItem];
    [windowMenu addItemWithTitle:en ? @"Bring All to Front" : @"前置全部窗口" action:@selector(arrangeInFront:) keyEquivalent:@""];
    NSApp.windowsMenu = windowMenu;
    NSApp.helpMenu = helpMenu;
}

+ (void)item:(NSUInteger)index section:(uint8_t)section title:(const char *)title
         key:(unichar)key modifiers:(uint8_t)modifiers state:(uint8_t)state {
    BOOL enabled = (state & 1) != 0;
    BOOL checked = (state & 2) != 0;
    NSMenuItem *item = items[@(index)];
    if (!item) {
        NSMenu *parent;
        switch (section) {
            case 1: case 3: case 4: case 5: parent = fileMenu; break;
            case 2:
                [fileMenu addItemWithTitle:recentMenu.title action:nil keyEquivalent:@""].submenu = recentMenu;
                parent = recentMenu;
                break;
            case 6: parent = editMenu; break;
            case 7: case 8: case 9: parent = viewMenu; break;
            case 10: parent = windowMenu; break;
            default: parent = helpMenu; break;
        }
        if (section != lastSection && (parent == fileMenu || parent == viewMenu) && parent.numberOfItems) {
            [parent addItem:NSMenuItem.separatorItem];
        }
        lastSection = section;
        item = [parent addItemWithTitle:@"" action:@selector(run:) keyEquivalent:@""];
        item.target = self;
        item.tag = index;
        items[@(index)] = item;
    }
    item.title = [NSString stringWithUTF8String:title];
    item.keyEquivalent = key ? [NSString stringWithCharacters:&key length:1] : @"";
    item.keyEquivalentModifierMask = ((modifiers & 1) ? NSEventModifierFlagCommand : 0)
                                   | ((modifiers & 2) ? NSEventModifierFlagControl : 0)
                                   | ((modifiers & 4) ? NSEventModifierFlagOption : 0)
                                   | ((modifiers & 8) ? NSEventModifierFlagShift : 0);
    item.representedObject = @(enabled);
    item.enabled = enabled;
    item.state = checked ? NSControlStateValueOn : NSControlStateValueOff;
    if (section == 2) {
        for (NSMenuItem *project in recentMenu.itemArray) {
            project.representedObject = @(enabled);
            project.enabled = enabled;
        }
    }
}

+ (void)recent:(NSUInteger)index title:(const char *)title {
    if (recentMenu.numberOfItems == 1) [recentMenu insertItem:NSMenuItem.separatorItem atIndex:0];
    NSMenuItem *item = [recentMenu insertItemWithTitle:[NSString stringWithUTF8String:title]
        action:@selector(run:) keyEquivalent:@"" atIndex:recentMenu.numberOfItems - 2];
    item.target = self;
    item.tag = index;
    item.representedObject = recentMenu.itemArray.lastObject.representedObject;
    item.enabled = [item.representedObject boolValue];
}
@end
