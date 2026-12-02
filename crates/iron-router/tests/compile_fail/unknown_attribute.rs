// expect: route `Home`: unknown attribute #[rout("/")]
iron_router::routes! {
    pub enum Route {
        #[route("/")]
        #[rout("/")]
        Home,
    }
}
