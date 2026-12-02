// expect: named `Missing` found for enum `Route`
iron_router::routes! {
    pub enum Route {
        #[route("/")]
        Home,
    }
}

pub fn open() -> Route {
    Route::Missing
}
