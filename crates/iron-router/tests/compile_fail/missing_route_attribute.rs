// expect: route `Home` needs #[route("/pattern")] or #[web("/pattern")]
iron_router::routes! {
    pub enum Route {
        Home,
    }
}
