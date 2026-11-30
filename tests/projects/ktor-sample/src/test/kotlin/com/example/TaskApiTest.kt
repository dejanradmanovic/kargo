package com.example

import com.example.config.ServiceConfig
import com.example.model.ErrorResponse
import com.example.model.HealthResponse
import com.example.model.NewTask
import com.example.model.Task
import com.example.model.TaskPatch
import io.ktor.client.HttpClient
import io.ktor.client.call.body
import io.ktor.client.plugins.contentnegotiation.ContentNegotiation
import io.ktor.client.request.delete
import io.ktor.client.request.get
import io.ktor.client.request.patch
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsText
import io.ktor.http.ContentType
import io.ktor.http.HttpStatusCode
import io.ktor.http.contentType
import io.ktor.serialization.kotlinx.json.json
import io.ktor.server.testing.ApplicationTestBuilder
import io.ktor.server.testing.testApplication
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * The service through its own HTTP surface: `testApplication` runs the real
 * module — serialization, status pages, routing — without binding a port.
 */
class TaskApiTest {

    @Test
    fun `health reports the configured service identity`() = withService { client ->
        val health: HealthResponse = client.get("/health").body()

        assertEquals("ok", health.status, "a freshly booted service is healthy")
        assertEquals("ktor-sample", health.service, "health names the service from BuildConfig")
        assertEquals("test", health.environment, "health reports the environment it was configured with")
    }

    @Test
    fun `a created task is returned with an id and comes back on the list`() = withService { client ->
        val created: Task = client.postTask(NewTask("write the manifest")).let {
            assertEquals(HttpStatusCode.Created, it.status, "POST /api/tasks creates")
            it.body()
        }

        assertTrue(created.id.isNotEmpty(), "the service stamps the id")
        assertEquals("write the manifest", created.title, "the title survives the round trip")

        val listed: List<Task> = client.get("/api/tasks").body()
        assertEquals(listOf(created), listed, "the created task is the only one listed")
    }

    @Test
    fun `patching a task toggles only the fields the body carries`() = withService { client ->
        val created: Task = client.postTask(NewTask("review the lockfile")).body()

        val patched: Task = client.patch("/api/tasks/${created.id}") {
            contentType(ContentType.Application.Json)
            setBody(TaskPatch(done = true))
        }.body()

        assertEquals(true, patched.done, "the patched field changed")
        assertEquals(created.title, patched.title, "the untouched field did not")
        assertEquals(created.createdAt, patched.createdAt, "patching does not restamp creation time")
    }

    @Test
    fun `deleting a task removes it and a second delete is a 404`() = withService { client ->
        val created: Task = client.postTask(NewTask("delete me")).body()

        assertEquals(
            HttpStatusCode.NoContent,
            client.delete("/api/tasks/${created.id}").status,
            "DELETE answers 204 with no body"
        )

        val repeated = client.delete("/api/tasks/${created.id}")
        assertEquals(HttpStatusCode.NotFound, repeated.status, "the second delete finds nothing")

        val error: ErrorResponse = repeated.body()
        assertEquals("not_found", error.error, "the 404 carries the shared error shape")
    }

    @Test
    fun `an unknown id is a 404 and a blank title is a 400`() = withService { client ->
        val missing = client.get("/api/tasks/does-not-exist")
        assertEquals(HttpStatusCode.NotFound, missing.status, "a missing task is not found")

        val invalid = client.postTask(NewTask("   "))
        assertEquals(HttpStatusCode.BadRequest, invalid.status, "a blank title is rejected")
        assertEquals(
            "invalid_request",
            invalid.body<ErrorResponse>().error,
            "validation failures are reported as invalid_request"
        )
    }

    @Test
    fun `an unrouted path answers with the shared error shape`() = withService { client ->
        val response = client.get("/nope")

        assertEquals(HttpStatusCode.NotFound, response.status, "there is no handler for that path")
        assertTrue(
            response.bodyAsText().contains("no_route"),
            "even an unmatched path answers JSON, got: ${response.bodyAsText()}"
        )
    }

    private fun withService(block: suspend ApplicationTestBuilder.(HttpClient) -> Unit) =
        testApplication {
            application { module(testConfig()) }
            val client = createClient {
                install(ContentNegotiation) { json() }
            }
            block(client)
        }

    private fun testConfig() = ServiceConfig(
        name = "ktor-sample",
        version = "0.1.0",
        host = "127.0.0.1",
        port = ServiceConfig.EPHEMERAL_PORT,
        environment = "test"
    )
}

private suspend fun HttpClient.postTask(task: NewTask) = post("/api/tasks") {
    contentType(ContentType.Application.Json)
    setBody(task)
}
