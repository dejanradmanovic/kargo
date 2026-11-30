package com.example.routes

import com.example.config.ServiceConfig
import com.example.model.HealthResponse
import io.ktor.server.response.respond
import io.ktor.server.routing.Route
import io.ktor.server.routing.get

/**
 * What a load balancer polls. It answers from memory only: a health check that
 * talks to a dependency reports that dependency's health, not this service's.
 */
fun Route.healthRoutes(config: ServiceConfig, startedAtMillis: Long = System.currentTimeMillis()) {
    get("/health") {
        call.respond(
            HealthResponse(
                status = "ok",
                service = config.name,
                version = config.version,
                environment = config.environment,
                uptimeMillis = System.currentTimeMillis() - startedAtMillis
            )
        )
    }
}
