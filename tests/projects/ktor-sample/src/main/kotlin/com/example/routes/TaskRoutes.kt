package com.example.routes

import com.example.model.NewTask
import com.example.model.TaskPatch
import com.example.service.TaskService
import io.ktor.http.HttpStatusCode
import io.ktor.server.application.ApplicationCall
import io.ktor.server.plugins.BadRequestException
import io.ktor.server.request.receive
import io.ktor.server.response.respond
import io.ktor.server.routing.Route
import io.ktor.server.routing.delete
import io.ktor.server.routing.get
import io.ktor.server.routing.patch
import io.ktor.server.routing.post
import io.ktor.server.routing.route

/**
 * The task resource. Every handler is one call into [TaskService]: failures
 * leave as exceptions and the StatusPages configuration turns them into the
 * response, so there is no error handling to repeat per route.
 */
fun Route.taskRoutes(service: TaskService) {
    route("/api/tasks") {
        get {
            call.respond(service.list())
        }

        get("{id}") {
            call.respond(service.get(call.taskId()))
        }

        post {
            call.respond(HttpStatusCode.Created, service.create(call.receive<NewTask>()))
        }

        patch("{id}") {
            call.respond(service.update(call.taskId(), call.receive<TaskPatch>()))
        }

        delete("{id}") {
            service.delete(call.taskId())
            call.respond(HttpStatusCode.NoContent)
        }
    }
}

private fun ApplicationCall.taskId(): String =
    parameters["id"] ?: throw BadRequestException("the path is missing a task id")
