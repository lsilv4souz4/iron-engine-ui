//! Rust's symbol names (the `v0` scheme), read back as paths.
//!
//! A program built without debug information still has the names of its
//! functions, as the compiler wrote them: `RNvNtCs…_3app4view4draw`. This
//! reads the path of such a name (`app::view::draw`). Generic arguments are
//! left out (`<…>`); what it cannot read stays as it came.

/// The path a `v0` name stands for, or `None` when it is not one or uses a
/// form this does not read.
pub(super) fn readable(symbol: &str) -> Option<String> {
    let body = symbol
        .strip_prefix("_R")
        .or_else(|| symbol.strip_prefix('R'))?;
    // A suffix the linker or the optimizer added (`.llvm.123`).
    let body = body.split('.').next().unwrap_or(body);
    if !body.is_ascii() {
        return None;
    }
    let mut reader = Reader {
        text: body.as_bytes(),
        at: 0,
        depth: 0,
    };
    let mut out = String::new();
    reader.path(&mut out)?;
    (!out.is_empty()).then_some(out)
}

struct Reader<'a> {
    text: &'a [u8],
    at: usize,
    depth: u32,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.get(self.at).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.at += 1;
        Some(byte)
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        if found {
            self.at += 1;
        }
        found
    }

    /// A number in base 62 ended by `_`; alone, `_` is 0.
    fn base62(&mut self) -> Option<usize> {
        if self.eat(b'_') {
            return Some(0);
        }
        let mut value = 0usize;
        loop {
            let digit = match self.next()? {
                b'_' => return value.checked_add(1),
                byte @ b'0'..=b'9' => byte - b'0',
                byte @ b'a'..=b'z' => byte - b'a' + 10,
                byte @ b'A'..=b'Z' => byte - b'A' + 36,
                _ => return None,
            };
            value = value.checked_mul(62)?.checked_add(usize::from(digit))?;
        }
    }

    /// `s<base62>_`, which tells two things of one name apart.
    fn disambiguator(&mut self) -> Option<()> {
        if self.eat(b's') {
            self.base62()?;
        }
        Some(())
    }

    fn identifier(&mut self) -> Option<String> {
        self.disambiguator()?;
        // Names with characters outside ASCII are encoded: not read here.
        if self.eat(b'u') {
            return None;
        }
        let mut len = 0usize;
        while let Some(digit @ b'0'..=b'9') = self.peek() {
            len = len
                .checked_mul(10)?
                .checked_add(usize::from(digit - b'0'))?;
            self.at += 1;
        }
        self.eat(b'_');
        let name = self.text.get(self.at..self.at.checked_add(len)?)?;
        self.at += len;
        std::str::from_utf8(name).ok().map(str::to_owned)
    }

    /// Reads what a back reference points to, with `read`, and comes back.
    fn back<R>(&mut self, read: impl FnOnce(&mut Self) -> Option<R>) -> Option<R> {
        let target = self.base62()?;
        if target >= self.at || self.depth > 32 {
            return None;
        }
        let after = std::mem::replace(&mut self.at, target);
        self.depth += 1;
        let result = read(self);
        self.depth -= 1;
        self.at = after;
        result
    }

    fn path(&mut self, out: &mut String) -> Option<()> {
        match self.next()? {
            b'C' => out.push_str(&self.identifier()?),
            b'N' => {
                let namespace = self.next()?;
                self.path(out)?;
                let name = self.identifier()?;
                out.push_str("::");
                match (namespace, name.is_empty()) {
                    (b'C', true) => out.push_str("{closure}"),
                    (b'S', true) => out.push_str("{shim}"),
                    (_, true) => out.push('_'),
                    (_, false) => out.push_str(&name),
                }
            }
            // An inherent impl is named by its type.
            b'M' => {
                self.disambiguator()?;
                self.path(&mut String::new())?;
                self.type_(out)?;
            }
            // A trait impl, or a trait's item on a type: `<Type as Trait>`.
            tag @ (b'X' | b'Y') => {
                if tag == b'X' {
                    self.disambiguator()?;
                    self.path(&mut String::new())?;
                }
                out.push('<');
                self.type_(out)?;
                out.push_str(" as ");
                self.path(out)?;
                out.push('>');
            }
            b'I' => {
                self.path(out)?;
                out.push_str("<…>");
                while !self.eat(b'E') {
                    self.generic_argument()?;
                }
            }
            b'B' => self.back(|reader| reader.path(out))?,
            _ => return None,
        }
        Some(())
    }

    fn generic_argument(&mut self) -> Option<()> {
        match self.peek()? {
            b'L' => {
                self.at += 1;
                self.base62().map(|_| ())
            }
            b'K' => {
                self.at += 1;
                self.constant()
            }
            _ => self.type_(&mut String::new()),
        }
    }

    fn constant(&mut self) -> Option<()> {
        if self.eat(b'B') {
            return self.back(Self::constant);
        }
        if self.eat(b'p') {
            return Some(());
        }
        // The type of the value, then its digits in base 16.
        self.next()?;
        self.eat(b'n');
        while self.next()? != b'_' {}
        Some(())
    }

    fn type_(&mut self, out: &mut String) -> Option<()> {
        let basic = |tag: u8| {
            Some(match tag {
                b'a' => "i8",
                b'b' => "bool",
                b'c' => "char",
                b'd' => "f64",
                b'e' => "str",
                b'f' => "f32",
                b'h' => "u8",
                b'i' => "isize",
                b'j' => "usize",
                b'l' => "i32",
                b'm' => "u32",
                b'n' => "i128",
                b'o' => "u128",
                b's' => "i16",
                b't' => "u16",
                b'u' => "()",
                b'v' => "...",
                b'x' => "i64",
                b'y' => "u64",
                b'z' => "!",
                b'p' => "_",
                _ => return None,
            })
        };
        let tag = self.peek()?;
        if let Some(name) = basic(tag) {
            self.at += 1;
            out.push_str(name);
            return Some(());
        }
        match tag {
            b'R' | b'Q' => {
                self.at += 1;
                if self.eat(b'L') {
                    self.base62()?;
                }
                out.push_str(if tag == b'R' { "&" } else { "&mut " });
                self.type_(out)
            }
            b'P' | b'O' => {
                self.at += 1;
                out.push_str(if tag == b'P' { "*const " } else { "*mut " });
                self.type_(out)
            }
            b'S' => {
                self.at += 1;
                out.push('[');
                self.type_(out)?;
                out.push(']');
                Some(())
            }
            b'A' => {
                self.at += 1;
                out.push('[');
                self.type_(out)?;
                out.push_str("; _]");
                self.constant()
            }
            b'T' => {
                self.at += 1;
                out.push('(');
                let mut first = true;
                while !self.eat(b'E') {
                    if !std::mem::take(&mut first) {
                        out.push_str(", ");
                    }
                    self.type_(out)?;
                }
                out.push(')');
                Some(())
            }
            b'B' => {
                self.at += 1;
                self.back(|reader| reader.type_(out))
            }
            // Function pointers and `dyn` are not read.
            b'F' | b'D' => None,
            _ => self.path(out),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::readable;

    #[test]
    fn names_of_the_compiler_read_as_paths() {
        for (symbol, path) in [
            (
                "RNvMs0_NtCsdwKuehFp48W_13iron_gpu_wgpu7orderedNtB5_15OrderedRenderer12render_inner",
                "iron_gpu_wgpu::ordered::OrderedRenderer::render_inner",
            ),
            (
                "RNvNtNtNtCsgxOKlCUR4t9_15iron_host_winit3app8renderer6record20render_ordered_scene",
                "iron_host_winit::app::renderer::record::render_ordered_scene",
            ),
            (
                "RNvMNtNtNtCsgxOKlCUR4t9_15iron_host_winit3app8renderer5frameNtB2_11WindowFrame4draw.llvm.9301344523048390976",
                "iron_host_winit::app::renderer::frame::WindowFrame::draw",
            ),
            (
                "RNvXNtNtCsgxOKlCUR4t9_15iron_host_winit3app7handlerNtB4_8WinitAppNtNtCs6pzQWyxDUgK_5winit11application18ApplicationHandler12window_event",
                "<iron_host_winit::app::WinitApp as winit::application::ApplicationHandler>::window_event",
            ),
            ("_RNCNvCs1234_3app4main0", "app::main::{closure}"),
            ("_RINvNtCs1234_3app4work3runmE", "app::work::run<…>"),
        ] {
            assert_eq!(readable(symbol).as_deref(), Some(path), "{symbol}");
        }
        // Long names with nested generic arguments and back references end.
        for symbol in [
            "RNvMs1_NtNtCse32JJ5O6R1_3std6thread9lifecycleINtB5_9JoinInnerINtNtCs5tl1yFn7Ubu_4core6option6OptionINtNtB12_6result6ResultTNtNtCsdwKuehFp48W_13iron_gpu_wgpu8material16MaterialComposerNtNtB21_8pipeline17PrimitiveRendererNtNtB21_13text_pipeline12TextRendererNtNtB21_16texture_pipeline15TextureRendererENtNtB21_12render_error11RenderErrorEEE4joinB21_",
            "RINvNtNtCs3NqoeBlpyx0_19iron_engine_runtime9conductor9dedicated12run_on_stackINtNtCs5tl1yFn7Ubu_4core6option6OptionINtNtB1i_6result6ResultTNtNtCsdwKuehFp48W_13iron_gpu_wgpu8material16MaterialComposerNtNtB2h_8pipeline17PrimitiveRendererNtNtB2h_13text_pipeline12TextRendererNtNtB2h_16texture_pipeline15TextureRendererENtNtB2h_12render_error11RenderErrorEENCINvNtB2h_7ordered19with_pipeline_stackB1P_NCNvMs0_B5K_NtB5K_15OrderedRenderer14build_composeds_0Es_0EB2h_",
            "RNCINvMs1_NtNtNtCs6pzQWyxDUgK_5winit13platform_impl7windows10event_loopINtB8_9EventLoopuE13run_on_demandNCINvMs4_NtBe_10event_loopINtB1N_9EventLoopuE7run_appNtNtCsgxOKlCUR4t9_15iron_host_winit3app8WinitAppE0E0B2z_.llvm.17827543637218570411",
        ] {
            let path = readable(symbol);
            println!("{path:?}");
            assert!(path.is_some(), "{symbol}");
        }
        // Not such a name, or cut short: left as it came.
        for symbol in [
            "NtWaitForSingleObject",
            "RtlUserThreadStart",
            "RNvNtCs12",
            "",
        ] {
            assert_eq!(readable(symbol), None, "{symbol}");
        }
    }
}
