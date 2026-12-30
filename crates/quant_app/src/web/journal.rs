//! The recorder gets a session-scoped operation, never the bearer itself.
//! The browser owns the camera lifecycle, Rust owns the Canvist document.

use canvist_extension_document::Document;
use canvist_extension_ink::Ink;
use canvist_extension_ink::InkHandle;
use canvist_extension_ink::InkStroke;
use canvist_extension_paragraph::Paragraph;
use canvist_headless::Doc;
use canvist_headless::Engine;
use canvist_headless::Format;
use js_sys::Promise;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::future_to_promise;
use web_sys::Element;

use super::Console;
use super::EXPIRED;
use super::Phase;
use super::api;

#[wasm_bindgen(raw_module = "/journal.js")]
extern "C" {
	pub(super) fn mount(root: &Element, journal: Journal, expires: f64);
	pub(super) fn unmount(root: &Element);
}

#[wasm_bindgen]
pub struct Journal {
	pub(super) console: Console,
	pub(super) generation: u64,
}

#[wasm_bindgen]
impl Journal {
	pub fn request(&self, operation: JsValue) -> Promise {
		let console = self.console.clone();
		let generation = self.generation;
		future_to_promise(async move {
			let handle = {
				let inner = console.0.borrow();
				match &inner.phase {
					Phase::Owner(handle, _) if inner.generation == generation => handle.clone(),
					_ => return Err(JsValue::NULL),
				}
			};
			let result = api::journal(&handle, operation).await;
			if console.0.borrow().generation != generation {
				return Err(JsValue::NULL);
			}
			if matches!(&result, Err(code) if code.as_f64() == Some(401.0)) {
				console.end(Some(EXPIRED));
			}
			result
		})
	}

	pub fn refresh(&self) {
		self.console.refresh();
	}

	pub fn sheet(&self, saved: Option<String>) -> Result<Sheet, JsValue> {
		if self.console.0.borrow().generation != self.generation {
			return Err(JsValue::NULL);
		}
		let engine = Engine::new(|builder| {
			builder.add(Document);
			builder.add(Paragraph);
			builder.add(Ink)
		})
		.map_err(|_| JsValue::NULL)?;
		let ink = engine.handles();
		let doc = if let Some(json) = saved {
			engine
				.parse(Format::Json, &json)
				.map_err(|_| JsValue::NULL)?
		} else {
			let mut doc = engine.create().map_err(|_| JsValue::NULL)?;
			doc.run(&ink.insert(600)).map_err(|_| JsValue::NULL)?;
			doc
		};
		let drawings = ink.drawings(doc.state());
		let [drawing] = drawings.as_slice() else {
			return Err(JsValue::NULL);
		};
		Ok(Sheet {
			ink,
			drawing: *drawing,
			doc,
		})
	}
}

/// The canvas only previews the current pointer movement. Canvist owns
/// stroke validation, undo, document loading and lossless serialization.
#[wasm_bindgen]
pub struct Sheet {
	ink: InkHandle,
	drawing: canvist_headless::canvist_model::BlockId,
	doc: Doc,
}

#[wasm_bindgen]
impl Sheet {
	pub fn undo(&mut self) -> Result<(), JsValue> {
		self.doc
			.run(&self.ink.undo_stroke(self.drawing))
			.map_err(|_| JsValue::NULL)?;
		Ok(())
	}

	pub fn stroke(&mut self, points: &[f32]) -> Result<(), JsValue> {
		let stroke = InkStroke {
			points,
			color: Some("#231d55"),
			width: Some(4.0),
		};
		let command = self
			.ink
			.add_stroke(self.drawing, &stroke)
			.map_err(|_| JsValue::NULL)?;
		self.doc.run(&command).map_err(|_| JsValue::NULL)?;
		Ok(())
	}

	pub fn document(&self) -> String {
		self.doc.export(Format::Json)
	}
}
