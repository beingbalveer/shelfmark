//! AppKit implementation of print/PDF export.
//!
//! Why not `WKWebView`? A spike on this host showed that `WKWebView.createPDF`
//! always returns one unpaginated, very tall page, and
//! `WKWebView.printOperation(with:)` produced an unbounded PDF (hundreds of
//! megabytes). AppKit's HTML ➜ `NSAttributedString` importer plus an
//! `NSTextView` paginates correctly and keeps tables and wrapped code intact,
//! so this bridge uses that instead even though the importer only understands
//! a conservative subset of HTML/CSS (see `src/export.rs`).
//!
//! AppKit requires all of this on the main thread. `runOperation()` also
//! blocks until the print panel closes, which is why the app is expected to
//! call this from a foreground handler rather than the background executor.

#![allow(unexpected_cfgs)] // objc 0.2's msg_send! probes `feature = "cargo-clippy"`.
#![allow(unsafe_op_in_unsafe_fn)] // Every AppKit call in this module is FFI.

use std::ffi::c_void;
use std::io::Read;
use std::path::Path;

use cocoa::base::{BOOL, NO, YES, id, nil};
use cocoa::foundation::{NSAutoreleasePool, NSData, NSPoint, NSRect, NSSize, NSString, NSURL};
use objc::{class, msg_send, sel, sel_impl};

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
        ".{stem}.shelfmark-{}-{}.pdf",
        std::process::id(),
        unique_suffix()
    ));

    // Preflight the destination directory before doing any AppKit work. A
    // save-job `runOperation()` reports success even when the destination is
    // unwritable, so the temp file is the real permission check.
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
        return Err(format!(
            "AppKit did not produce a PDF at {}",
            path.display()
        ));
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
        eprintln!(
            "probe: page {:?}",
            msg_send![print_info, imageablePageBounds] as NSRect
        );
        let attributed = attributed_html(html)?;
        eprintln!("probe: attributed len {}", msg_send![attributed, length] as usize);
        let view = text_view(attributed, print_info);

        let disposition = NSString::alloc(nil).init_str("NSPrintSaveJob");
        let _: () = msg_send![print_info, setJobDisposition: disposition];
        let current: id = msg_send![print_info, jobDisposition];
        eprintln!(
            "probe: disposition {}",
            std::ffi::CStr::from_ptr(NSString::UTF8String(current)).to_string_lossy()
        );

        let url = NSURL::fileURLWithPath_(
            nil,
            NSString::alloc(nil).init_str(destination.to_string_lossy().as_ref()),
        );
        let dictionary: id = msg_send![print_info, dictionary];
        let key = NSString::alloc(nil).init_str("NSPrintJobSavingURL");
        let _: () = msg_send![dictionary, setObject: url forKey: key];
        let stored: id = msg_send![dictionary, objectForKey: key];
        eprintln!(
            "probe: stored url {}",
            std::ffi::CStr::from_ptr(NSString::UTF8String(msg_send![stored, absoluteString]))
                .to_string_lossy()
        );

        let operation: id = msg_send![
            class!(NSPrintOperation),
            printOperationWithView: view
            printInfo: print_info
        ];
        let mut failure = None;
        if operation == nil {
            failure = Some("AppKit could not create a print operation.".to_string());
        } else {
            let _: () = msg_send![operation, setShowsPrintPanel: NO];
            let _: () = msg_send![operation, setShowsProgressPanel: NO];
            let success: BOOL = msg_send![operation, runOperation];
            eprintln!(
                "probe: runOperation {success} exists {} len {:?}",
                destination.exists(),
                std::fs::metadata(destination).map(|meta| meta.len())
            );
            if success == NO {
                failure = Some("AppKit could not write the PDF.".to_string());
            }
        }

        let _: () = msg_send![view, release];
        let _: () = msg_send![attributed, release];
        let _: () = msg_send![disposition, release];
        let _: () = msg_send![key, release];
        let _: () = msg_send![print_info, release];

        match failure {
            Some(error) => Err(error),
            None => Ok(()),
        }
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
        let mut failure = None;
        if operation == nil {
            failure = Some("AppKit could not create a print operation.".to_string());
        } else {
            let _: () = msg_send![operation, setShowsPrintPanel: YES];
            let _: () = msg_send![operation, setShowsProgressPanel: YES];
            let _: BOOL = msg_send![operation, runOperation];
        }

        let _: () = msg_send![view, release];
        let _: () = msg_send![attributed, release];
        let _: () = msg_send![print_info, release];

        match failure {
            Some(error) => Err(error),
            None => Ok(()),
        }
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

/// Build the offscreen text view that both Export and Print share. Its width
/// is the printable page width, and long lines soft-wrap because the text
/// container tracks that width.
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
