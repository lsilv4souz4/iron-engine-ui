// expect: route `Item`: a pattern parameter has no field of that name
iron_router::routes! {
    pub enum Route {
        #[route("/items/:id")]
        Item { ident: u32 },
    }
}
