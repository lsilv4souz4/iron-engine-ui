//! # HTML5 Semantic Tags
//!
//! Each node of the engine tree can carry an HTML5 semantic tag
//! that defines accessibility, ARIA roles and structural behavior.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HtmlTag {
    #[default]
    Div,
    Main,
    Header,
    Nav,
    Section,
    Article,
    Aside,
    Footer,
    Dialog,
    Details,
    Summary,
    Table,
    Thead,
    Tbody,
    Tr,
    Th,
    Td,
    Form,
    Fieldset,
    Label,
    Input,
    Select,
    Button,
    Progress,
    Meter,
    Output,
    Canvas,
    Span,
    P,
}

impl HtmlTag {
    pub fn is_landmark(self) -> bool {
        matches!(
            self,
            Self::Main
                | Self::Header
                | Self::Nav
                | Self::Section
                | Self::Article
                | Self::Aside
                | Self::Footer
        )
    }

    pub fn is_form_control(self) -> bool {
        matches!(
            self,
            Self::Input | Self::Select | Self::Button | Self::Form | Self::Fieldset
        )
    }
}
