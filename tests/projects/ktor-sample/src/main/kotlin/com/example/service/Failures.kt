package com.example.service

/** A request the service rejects before it reaches the store. */
class ValidationException(message: String) : IllegalArgumentException(message)

class TaskNotFoundException(id: String) : NoSuchElementException("no task with id `$id`")
