// expect: route `Docs`: '*rest' must be the last segment
iron_router::routes! {
    pub enum Route {
        #[route("/docs/*path/edit")]
        Docs { path: String },
    }
}
