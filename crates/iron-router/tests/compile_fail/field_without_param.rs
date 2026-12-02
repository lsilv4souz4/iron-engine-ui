// expect: route `Item`: a field is not a parameter of the pattern
iron_router::routes! {
    pub enum Route {
        #[route("/items")]
        Item { id: u32 },
    }
}
