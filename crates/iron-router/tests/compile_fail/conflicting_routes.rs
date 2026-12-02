// expect: route `ById`: another route matches the same URLs (same path shape)
// expect: route `ByName`: another route matches the same URLs (same path shape)
iron_router::routes! {
    pub enum Route {
        #[route("/items/:id")]
        ById { id: u32 },
        #[route("/items/:name")]
        ByName { name: String },
    }
}
