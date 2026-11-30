package com.example

import java.net.URI
import java.net.http.HttpClient
import java.net.http.HttpRequest
import java.net.http.HttpResponse
import java.time.Duration

/**
 * A startup smoke test: boot the real server, call it over a real socket, and
 * report whether it answered. It is what a container's `HEALTHCHECK` or a
 * deploy gate runs, and it is how the end-to-end suite drives `kargo run`
 * without leaving a server listening behind it.
 *
 * `java.net.http` rather than a Ktor client on purpose — a self-check that
 * shares its HTTP stack with the server under test can pass because both
 * halves are broken the same way.
 */
class SelfCheck(private val port: Int, private val paths: List<String> = DEFAULT_PATHS) {
    private val client = HttpClient.newBuilder().connectTimeout(TIMEOUT).build()

    /** True when every path answered 200. Prints one line per probe either way. */
    fun run(): Boolean {
        println("self-check on http://127.0.0.1:$port")
        return paths.map(::probe).all { it }
    }

    private fun probe(path: String): Boolean {
        val request = HttpRequest.newBuilder(URI.create("http://127.0.0.1:$port$path"))
            .timeout(TIMEOUT)
            .GET()
            .build()

        return runCatching { client.send(request, HttpResponse.BodyHandlers.ofString()) }
            .fold(
                onSuccess = { response ->
                    println("  GET $path -> ${response.statusCode()} ${response.body().oneLine()}")
                    response.statusCode() == HTTP_OK
                },
                onFailure = { failure ->
                    println("  GET $path -> failed: ${failure.message}")
                    false
                }
            )
    }

    private fun String.oneLine(): String = replace(WHITESPACE, " ").take(MAX_BODY_PREVIEW)

    private companion object {
        val DEFAULT_PATHS = listOf("/health", "/api/tasks")
        val WHITESPACE = Regex("\\s+")
        val TIMEOUT: Duration = Duration.ofSeconds(5)
        const val HTTP_OK = 200
        const val MAX_BODY_PREVIEW = 120
    }
}
