// expect: route `Home`: the pattern must start with '/'
iron_router::routes! {
    pub enum Route {
        #[route("home")]
        Home,
    }
}
