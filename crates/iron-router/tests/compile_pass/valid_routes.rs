// The control case: a valid table compiles with the same command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
}

iron_router::routes! {
    #[tabs(Tab)]
    pub enum Route {
        #[shell(Tab::Home)]
        #[route("/")]
        Home,
        #[nest(Route::Home)]
        #[route("/items/:id?:q")]
        Item { id: u32, q: Option<String> },
        #[route("/*rest")]
        NotFound { rest: Vec<String> },
    }
}
