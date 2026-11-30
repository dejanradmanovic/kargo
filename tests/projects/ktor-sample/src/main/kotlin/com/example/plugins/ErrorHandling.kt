package com.example.plugins

import com.example.model.ErrorResponse
import com.example.service.TaskNotFoundException
import com.example.service.ValidationException
import io.ktor.http.HttpStatusCode
import io.ktor.server.application.Application
import io.ktor.server.application.install
import io.ktor.server.application.log
import io.ktor.server.plugins.BadRequestException
import io.ktor.server.plugins.statuspages.StatusPages
import io.ktor.server.response.respond

/**
 * Every failure leaves as an [ErrorResponse], so a client parses one shape
 * whether it sent a bad body, asked for a task that is gone, or hit a bug.
 *
 * The `Throwable` arm is last on purpose: StatusPages picks the closest match,
 * so the specific arms above still win.
 */
fun Application.configureErrorHandling() {
    install(StatusPages) {
        exception<ValidationException> { call, cause ->
            call.respond(HttpStatusCode.BadRequest, ErrorResponse("invalid_request", cause.message ?: "invalid request"))
        }
        exception<BadRequestException> { call, cause ->
            call.respond(
                HttpStatusCode.BadRequest,
                ErrorResponse("malformed_body", cause.message ?: "could not parse the request body")
            )
        }
        exception<TaskNotFoundException> { call, cause ->
            call.respond(HttpStatusCode.NotFound, ErrorResponse("not_found", cause.message ?: "not found"))
        }
        exception<Throwable> { call, cause ->
            call.application.log.error("unhandled failure", cause)
            call.respond(HttpStatusCode.InternalServerError, ErrorResponse("internal_error", "unexpected failure"))
        }
        status(HttpStatusCode.NotFound) { call, status ->
            call.respond(status, ErrorResponse("no_route", "no handler for this path"))
        }
    }
}
