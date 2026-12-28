//! AppKit implementation of print and PDF export.
//!
//! PDF export does not use `NSPrintOperation`'s save job: under GPUI's
//! `NSApplication` the save-job operation returns failure (and sometimes
//! claims success without writing a byte), even though the same code works in
//! a plain AppKit process. Instead the document is paginated with
//! `NSLayoutManager` and drawn into a `CGPDFContext`, which is deterministic
//! and gives us full control over page size and margins.
//!
//! Printing keeps `NSPrintOperation` with the standard print panel; that path
//! works when the app window is on screen, which is the only way a user can
//! trigger it.
//!
//! AppKit requires all of this on the main thread. `runOperation()` also
//! blocks until the print panel closes, which is why the app calls this from
//! a foreground handler rather than the background executor.

#![allow(unexpected_cfgs)] // objc 0.2's msg_send! probes `feature = "cargo-clippy"`.
#![allow(unsafe_op_in_unsafe_fn)]
// Every AppKit call in this module is FFI.
// cocoa 0.27 deprecates its AppKit bindings in favor of objc2, which this
// module still bridges through the existing objc 0.2 API.
#![allow(deprecated)]

use std::ffi::c_void;
use std::path::Path;

use cocoa::base::{BOOL, NO, YES, id, nil};
use cocoa::foundation::{
    NSAutoreleasePool, NSData, NSPoint, NSRange, NSRect, NSSize, NSString, NSURL,
};
use objc::{class, msg_send, sel, sel_impl};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPDFContextCreateWithURL(
        url: *const c_void,
        media_box: *const CGRect,
        auxiliary_info: *const c_void,
    ) -> *mut c_void;
    fn CGContextBeginPage(context: *mut c_void, media_box: *const CGRect);
    fn CGContextEndPage(context: *mut c_void);
    fn CGPDFContextClose(context: *mut c_void);
    fn CGContextRelease(context: *mut c_void);
    fn CGContextSaveGState(context: *mut c_void);
    fn CGContextRestoreGState(context: *mut c_void);
    fn CGContextTranslateCTM(context: *mut c_void, tx: f64, ty: f64);
    fn CGContextScaleCTM(context: *mut c_void, sx: f64, sy: f64);
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Render `html` to a paginated PDF at `path`, replacing any existing file.
pub fn export_pdf(html: &str, path: &Path) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "document".to_string());
    let temp_path = parent.join(format!(
        "shelfmark-{stem}-{}-{}.pdf",
        std::process::id(),
        unique_suffix()
    ));

    // Preflight the destination directory before doing any rendering. The
    // open below is the real permission check: `create` also proves the path
    // is writable before we hand it to Core Graphics.
    std::fs::File::create(&temp_path)
        .map_err(|error| format!("Could not write to {}: {error}", parent.display()))?;

    let outcome = unsafe { export_pdf_to(html, &temp_path) };
    if let Err(error) = outcome {
        let _ = std::fs::remove_file(&temp_path);
        return Err(error);
    }

    let valid = std::fs::metadata(&temp_path)
        .map(|metadata| metadata.len() > 5)
        .unwrap_or(false)
        && is_pdf(&temp_path).unwrap_or(false);
    if !valid {
        let _ = std::fs::remove_file(&temp_path);
        return Err(format!("Could not render a PDF at {}", path.display()));
    }

    std::fs::rename(&temp_path, path).map_err(|error| {
        let _ = std::fs::remove_file(&temp_path);
        format!("Could not save {}: {error}", path.display())
    })
}

/// Open the system print panel for `html`.
///
/// A cancelled panel is not an error: AppKit's `runOperation()` returns
/// `NO` for both cancellation and failure, so the status bar stays quiet and
/// the panel itself is the feedback.
pub fn print_document(html: &str) -> Result<(), String> {
    unsafe { print_document_impl(html) }
}

unsafe fn export_pdf_to(html: &str, destination: &Path) -> Result<(), String> {
    let pool = NSAutoreleasePool::new(nil);
    let result = (|| {
        let print_info = copy_shared_print_info()?;
        let attributed = attributed_html(html)?;
        let (paper, imageable) = page_geometry(print_info)?;

        let storage: id = msg_send![class!(NSTextStorage), alloc];
        let storage: id = msg_send![storage, initWithAttributedString: attributed];
        let layout: id = msg_send![class!(NSLayoutManager), new];
        let _: () = msg_send![storage, addLayoutManager: layout];

        // One text container per page. NSLayoutManager fills them in order,
        // so each container's glyph range is exactly that page's content.
        let mut pages: Vec<(id, NSRange)> = Vec::new();
        let total_glyphs: usize = msg_send![storage, length];
        let mut laid_out = 0usize;
        while laid_out < total_glyphs && pages.len() < 10_000 {
            let container: id = msg_send![class!(NSTextContainer), alloc];
            let container: id = msg_send![
                container,
                initWithContainerSize: NSSize::new(imageable.size.width, imageable.size.height)
            ];
            let _: () = msg_send![container, setWidthTracksTextView: NO];
            let _: () = msg_send![container, setLineFragmentPadding: 0.0];
            let _: () = msg_send![layout, addTextContainer: container];
            let range: NSRange = msg_send![layout, glyphRangeForTextContainer: container];
            if range.length == 0 {
                let _: () = msg_send![container, release];
                break;
            }
            laid_out = range.location as usize + range.length as usize;
            pages.push((container, range));
        }
        if pages.is_empty() {
            // An empty document still deserves a valid one-page PDF.
            let container: id = msg_send![class!(NSTextContainer), alloc];
            let container: id = msg_send![
                container,
                initWithContainerSize: NSSize::new(imageable.size.width, imageable.size.height)
            ];
            let _: () = msg_send![layout, addTextContainer: container];
            pages.push((container, NSRange::new(0, 0)));
        }

        let url = NSURL::fileURLWithPath_(
            nil,
            NSString::alloc(nil).init_str(destination.to_string_lossy().as_ref()),
        );
        let media_box = CGRect {
            x: 0.0,
            y: 0.0,
            width: paper.width,
            height: paper.height,
        };
        let pdf = CGPDFContextCreateWithURL(url as *const c_void, &media_box, std::ptr::null());
        if pdf.is_null() {
            let _: () = msg_send![layout, release];
            let _: () = msg_send![storage, release];
            let _: () = msg_send![attributed, release];
            let _: () = msg_send![print_info, release];
            return Err("Could not create the PDF document.".to_string());
        }

        let graphics_context: id =
            msg_send![class!(NSGraphicsContext), graphicsContextWithCGContext: pdf flipped: YES];
        let _: () = msg_send![class!(NSGraphicsContext), saveGraphicsState];
        let _: () = msg_send![class!(NSGraphicsContext), setCurrentContext: graphics_context];

        // In a flipped context the imageable area's top edge is measured from
        // the top of the paper; its left edge is unchanged.
        let left = imageable.origin.x;
        let top = paper.height - (imageable.origin.y + imageable.size.height);

        for (_, range) in &pages {
            CGContextBeginPage(pdf, &media_box);
            // CGPDFContext is bottom-left based; flip it so the AppKit
            // graphics context below can draw with a top-left origin.
            CGContextSaveGState(pdf);
            CGContextTranslateCTM(pdf, 0.0, media_box.height);
            CGContextScaleCTM(pdf, 1.0, -1.0);
            let _: () = msg_send![
                layout,
                drawGlyphsForGlyphRange: *range
                atPoint: NSPoint::new(left, top)
            ];
            CGContextRestoreGState(pdf);
            CGContextEndPage(pdf);
        }

        let _: () = msg_send![class!(NSGraphicsContext), restoreGraphicsState];
        CGPDFContextClose(pdf);
        CGContextRelease(pdf);

        for (container, _) in &pages {
            let _: () = msg_send![*container, release];
        }
        let _: () = msg_send![layout, release];
        let _: () = msg_send![storage, release];
        let _: () = msg_send![attributed, release];
        let _: () = msg_send![print_info, release];
        Ok(())
    })();
    let _: () = msg_send![pool, drain];
    result
}

unsafe fn print_document_impl(html: &str) -> Result<(), String> {
    let pool = NSAutoreleasePool::new(nil);
    let result = (|| {
        let print_info = copy_shared_print_info()?;
        let attributed = attributed_html(html)?;
        let view = text_view(attributed, print_info);

        let operation: id = msg_send![
            class!(NSPrintOperation),
            printOperationWithView: view
            printInfo: print_info
        ];
        if operation == nil {
            let _: () = msg_send![view, release];
            let _: () = msg_send![attributed, release];
            let _: () = msg_send![print_info, release];
            return Err("AppKit could not create a print operation.".to_string());
        }

        let _: () = msg_send![operation, setShowsPrintPanel: YES];
        let _: () = msg_send![operation, setShowsProgressPanel: YES];
        // A cancelled panel also returns NO; the panel is its own feedback.
        let _: BOOL = msg_send![operation, runOperation];

        let _: () = msg_send![view, release];
        let _: () = msg_send![attributed, release];
        let _: () = msg_send![print_info, release];
        Ok(())
    })();
    let _: () = msg_send![pool, drain];
    result
}

unsafe fn copy_shared_print_info() -> Result<id, String> {
    let shared: id = msg_send![class!(NSPrintInfo), sharedPrintInfo];
    if shared == nil {
        return Err("AppKit did not return shared print settings.".to_string());
    }
    let copied: id = msg_send![shared, copy];
    if copied == nil {
        return Err("AppKit could not copy the print settings.".to_string());
    }
    Ok(copied)
}

/// Paper size and the printable area inside its margins.
unsafe fn page_geometry(print_info: id) -> Result<(NSSize, NSRect), String> {
    let paper: NSSize = msg_send![print_info, paperSize];
    let imageable: NSRect = msg_send![print_info, imageablePageBounds];
    if paper.width < 1.0 || paper.height < 1.0 {
        return Err("AppKit returned an invalid page size.".to_string());
    }
    if imageable.size.width < 1.0 || imageable.size.height < 1.0 {
        return Err("AppKit returned an invalid printable area.".to_string());
    }
    Ok((paper, imageable))
}

unsafe fn attributed_html(html: &str) -> Result<id, String> {
    let data =
        NSData::dataWithBytes_length_(nil, html.as_ptr() as *const c_void, html.len() as u64);
    if data == nil {
        return Err("Could not encode the document for rendering.".to_string());
    }

    let allocated: id = msg_send![class!(NSAttributedString), alloc];
    let mut attributes: id = nil;
    let attributed: id = msg_send![
        allocated,
        initWithHTML: data
        documentAttributes: &mut attributes
    ];
    if attributed == nil {
        return Err("AppKit could not render the document's HTML.".to_string());
    }
    Ok(attributed)
}

/// Build the offscreen text view used by Print. Its width is the printable
/// page width, and long lines soft-wrap because the text container tracks
/// that width.
unsafe fn text_view(attributed: id, print_info: id) -> id {
    let page: NSRect = msg_send![print_info, imageablePageBounds];
    let width = if page.size.width > 1.0 {
        page.size.width
    } else {
        612.0
    };
    let height = if page.size.height > 1.0 {
        page.size.height
    } else {
        792.0
    };

    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height));
    let allocated: id = msg_send![class!(NSTextView), alloc];
    let view: id = msg_send![allocated, initWithFrame: frame];
    let _: () = msg_send![view, setEditable: NO];
    let _: () = msg_send![view, setSelectable: NO];
    let _: () = msg_send![view, setRichText: YES];
    let _: () = msg_send![view, setVerticallyResizable: YES];
    let _: () = msg_send![view, setHorizontallyResizable: NO];
    let _: () = msg_send![view, setTextContainerInset: NSSize::new(0.0, 0.0)];

    let container: id = msg_send![view, textContainer];
    let _: () = msg_send![container, setWidthTracksTextView: YES];
    let _: () = msg_send![container, setContainerSize: NSSize::new(width, f64::MAX)];

    let storage: id = msg_send![view, textStorage];
    let _: () = msg_send![storage, setAttributedString: attributed];
    let _: () = msg_send![container, setContainerSize: NSSize::new(width, f64::MAX)];

    view
}

fn is_pdf(path: &Path) -> std::io::Result<bool> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut header = [0u8; 5];
    file.read_exact(&mut header)?;
    Ok(&header == b"%PDF-")
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default()
}
