package com.example

import com.example.config.ServiceConfig
import com.example.plugins.configureErrorHandling
import com.example.plugins.configureMonitoring
import com.example.plugins.configureSerialization
import com.example.repository.InMemoryTaskRepository
import com.example.routes.healthRoutes
import com.example.routes.taskRoutes
import com.example.service.TaskService
import io.ktor.server.application.Application
import io.ktor.server.engine.embeddedServer
import io.ktor.server.netty.Netty
import io.ktor.server.routing.routing
import kotlinx.coroutines.runBlocking
import kotlin.system.exitProcess

/** `kargo run -- --self-check` boots the service, probes it, and exits. */
const val SELF_CHECK_FLAG: String = "--self-check"

/**
 * Wiring, and nothing else: the plugins, the dependency graph, the routes.
 *
 * `testApplication` installs this the same way `main` does, which is what
 * makes the tests exercise the real pipeline rather than a stand-in.
 */
fun Application.module(config: ServiceConfig = ServiceConfig.fromEnvironment()) {
    val service = TaskService(InMemoryTaskRepository())

    configureSerialization()
    configureMonitoring()
    configureErrorHandling()

    routing {
        healthRoutes(config)
        taskRoutes(service)
    }
}

fun main(args: Array<String>) {
    val selfCheck = args.contains(SELF_CHECK_FLAG)
    val config = ServiceConfig.fromEnvironment().let {
        if (selfCheck) it.copy(port = ServiceConfig.EPHEMERAL_PORT) else it
    }
    val server = embeddedServer(Netty, port = config.port, host = config.host) { module(config) }

    if (!selfCheck) {
        server.start(wait = true)
        return
    }

    server.start(wait = false)
    val port = runBlocking { server.engine.resolvedConnectors().first().port }
    val healthy = SelfCheck(port).run()
    server.stop(gracePeriodMillis = 0, timeoutMillis = SHUTDOWN_TIMEOUT_MILLIS)
    if (!healthy) exitProcess(1)
}

private const val SHUTDOWN_TIMEOUT_MILLIS = 1_000L
