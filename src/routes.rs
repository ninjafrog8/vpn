use route_manager::{AsyncRouteManager, Route};

pub async fn cleanup(manager: &mut AsyncRouteManager, route: &Route) {
    if let Err(e) = manager.delete(route).await {
        eprintln!("WARNING: Failed to delete route: {}", e);
    }
}

pub async fn cleanup_routes(manager: &mut AsyncRouteManager, routes: &Vec<Route>) {
    println!("Cleaning up routes");

    for route in routes {
        cleanup(manager, route).await;
    }
}
