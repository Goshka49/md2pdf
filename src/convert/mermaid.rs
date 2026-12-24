//! Mermaid diagrams.

use super::*;

/// Whether the language of a code block is Mermaid.
pub(super) fn is_mermaid(info: &str) -> bool {
    sanitize_lang(info).eq_ignore_ascii_case("mermaid")
}

impl<'e> TypstWriter<'_, 'e> {
    /// Diagram. Consumes up to its end. `figure_caption` holds its caption.
    pub(super) fn mermaid(&mut self, it: &mut Events<'e>, info: &str) {
        let source = code_text(it);
        let caption = self.figure_caption.take();
        let options = &self.opts.mermaid;
        let problem = options
            .enabled
            .then_some(options.problem.as_ref())
            .flatten();
        if let Some(problem) = problem {
            // Once for all the diagrams.
            if !self.warnings.iter().any(|(_, warning)| warning == problem) {
                self.warn(problem.clone());
            }
        }
        if !options.enabled {
            return self.diagram_as_code(&source, info, caption);
        }
        match options.draw(&source) {
            Ok(drawing) => self.diagram(&drawing, caption),
            Err(problem) => {
                self.warn(format!("Mermaid diagram shown as code: {problem}"));
                self.diagram_as_code(&source, info, caption);
            }
        }
    }

    fn diagram(&mut self, drawing: &crate::mermaid::Drawing, caption: Option<String>) {
        let options = &self.opts.mermaid;
        let wide = options
            .probe(drawing)
            .is_some_and(|probe| self.measure(probe).wide);
        if wide {
            // One page per diagram, as for the images.
            self.close_landscape();
        }
        self.orient(wide);
        self.sep();
        let call = options.call(drawing);
        self.out.push_str(&match caption {
            Some(caption) => format!("#figure({call}, kind: image, caption: [{caption}])"),
            None => format!("#align({}, {call})", self.align.unwrap_or("center")),
        });
        self.pending_sep = true;
    }

    /// Source of a diagram. The caption stays under it, so that the numbers of
    /// the figures are the same.
    fn diagram_as_code(&mut self, source: &str, info: &str, caption: Option<String>) {
        self.write_code(source, info);
        if let Some(caption) = caption {
            let nothing = images::NOTHING;
            self.out.push_str(&format!(
                "\n#figure({nothing}, kind: image, caption: [{caption}])"
            ));
        }
    }
}
