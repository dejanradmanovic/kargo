package com.example.service

import com.example.model.NewTask
import com.example.model.Task
import com.example.model.TaskPatch
import com.example.repository.TaskRepository
import java.time.Clock
import java.util.UUID

/**
 * The rules, in one place: what a valid task looks like, what a missing one
 * means, and who stamps the id and the creation time.
 *
 * The clock and the id source are constructor arguments because a test that
 * cannot pin them has to assert around them instead of on them.
 */
class TaskService(
    private val repository: TaskRepository,
    private val clock: Clock = Clock.systemUTC(),
    private val newId: () -> String = { UUID.randomUUID().toString() }
) {
    suspend fun list(): List<Task> = repository.all()

    suspend fun get(id: String): Task = repository.find(id) ?: throw TaskNotFoundException(id)

    suspend fun create(request: NewTask): Task = repository.save(
        Task(
            id = newId(),
            title = validTitle(request.title),
            done = request.done,
            createdAt = clock.instant().toString()
        )
    )

    suspend fun update(id: String, patch: TaskPatch): Task {
        val current = get(id)
        return repository.save(
            current.copy(
                title = patch.title?.let(::validTitle) ?: current.title,
                done = patch.done ?: current.done
            )
        )
    }

    suspend fun delete(id: String) {
        if (!repository.delete(id)) throw TaskNotFoundException(id)
    }

    private fun validTitle(title: String): String {
        val trimmed = title.trim()
        if (trimmed.isEmpty()) throw ValidationException("title must not be blank")
        if (trimmed.length > MAX_TITLE_LENGTH) {
            throw ValidationException("title must be at most $MAX_TITLE_LENGTH characters")
        }
        return trimmed
    }

    private companion object {
        const val MAX_TITLE_LENGTH = 140
    }
}
