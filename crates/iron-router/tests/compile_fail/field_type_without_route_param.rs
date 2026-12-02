// expect: the trait bound `Thing: RouteParam` is not satisfied
#[derive(Debug, Clone, PartialEq)]
pub struct Thing;

iron_router::routes! {
    pub enum Route {
        #[route("/things/:thing")]
        Item { thing: Thing },
    }
}
