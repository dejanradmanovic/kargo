package com.example

import com.example.model.NewTask
import com.example.model.Task
import com.example.model.TaskPatch
import com.example.repository.InMemoryTaskRepository
import com.example.service.TaskNotFoundException
import com.example.service.TaskService
import com.example.service.ValidationException
import kotlinx.coroutines.test.runTest
import java.time.Clock
import java.time.Instant
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue

/**
 * The rules, without a server: a pinned clock and a counting id source turn
 * "it stamped something" into an assertion on the exact value.
 */
class TaskServiceTest {

    private val epoch = Instant.parse("2026-01-01T00:00:00Z")

    private fun service(seed: List<Task> = emptyList()): TaskService {
        var next = 0
        return TaskService(
            repository = InMemoryTaskRepository(seed),
            clock = Clock.fixed(epoch, ZoneOffset.UTC),
            newId = { "task-${++next}" }
        )
    }

    @Test
    fun `create stamps the id and the creation time`() = runTest {
        val created = service().create(NewTask("ship the sample"))

        assertEquals("task-1", created.id, "ids come from the injected source")
        assertEquals(epoch.toString(), created.createdAt, "the creation time comes from the injected clock")
        assertEquals(false, created.done, "a new task starts open")
    }

    @Test
    fun `create trims the title and rejects one that is only whitespace`() = runTest {
        val service = service()

        assertEquals("trim me", service.create(NewTask("  trim me  ")).title, "surrounding whitespace is dropped")

        val failure = assertFailsWith<ValidationException>("a blank title is not a title") {
            service.create(NewTask("\t \n"))
        }
        assertTrue(
            failure.message!!.contains("must not be blank"),
            "the failure says what is wrong, got: ${failure.message}"
        )
    }

    @Test
    fun `create rejects a title past the length limit`() = runTest {
        assertFailsWith<ValidationException>("an over-long title is rejected") {
            service().create(NewTask("x".repeat(141)))
        }
    }

    @Test
    fun `update leaves the fields the patch omits alone`() = runTest {
        val service = service()
        val created = service.create(NewTask("first title"))

        val renamed = service.update(created.id, TaskPatch(title = "second title"))

        assertEquals("second title", renamed.title, "the patched field changed")
        assertEquals(created.done, renamed.done, "the omitted field did not")
        assertEquals(1, service.list().size, "an update does not create a second task")
    }

    @Test
    fun `get update and delete all fail loudly on an unknown id`() = runTest {
        val service = service()

        assertFailsWith<TaskNotFoundException>("get on a missing id") { service.get("nope") }
        assertFailsWith<TaskNotFoundException>("update on a missing id") { service.update("nope", TaskPatch(done = true)) }
        assertFailsWith<TaskNotFoundException>("delete on a missing id") { service.delete("nope") }
    }

    @Test
    fun `delete removes the task it names and leaves the rest`() = runTest {
        val service = service()
        val first = service.create(NewTask("keep"))
        val second = service.create(NewTask("drop"))

        service.delete(second.id)

        assertEquals(listOf(first), service.list(), "only the named task is gone")
    }
}
