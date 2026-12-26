module Api exposing
    ( createDigest
    , createInput
    , createIssue
    , createOutput
    , createSubscriber
    , deleteDigest
    , deleteInput
    , deleteIssue
    , deleteOutput
    , deleteSubscriber
    , devLogin
    , dryRunDigest
    , getBootstrap
    , getDigests
    , getInputs
    , getIssues
    , getOutputs
    , getSubscribers
    , getUsers
    , httpErrorToString
    , logout
    , publishIssue
    , testInput
    , testSendIssue
    , updateIssue
    , updateUserPermissions
    )

{-| HTTP client for the GossipGirl API.

Every mutation request (`POST`, `PUT`, `DELETE`) carries the
`X-GossipGirl-Request: 1` CSRF guard header.

-}

import Http
import Json.Decode as D exposing (Decoder)
import Json.Encode as E
import Types
    exposing
        ( Bootstrap
        , DigestDryRunResult
        , DigestRule
        , InputSource
        , Issue
        , OutputChannel
        , Permissions
        , Subscriber
        , TeamUser
        , TestFetchResult
        )


csrfHeaders : List Http.Header
csrfHeaders =
    [ Http.header "X-GossipGirl-Request" "1" ]


getJson : String -> Decoder a -> (Result Http.Error a -> msg) -> Cmd msg
getJson url decoder toMsg =
    Http.get
        { url = url
        , expect = Http.expectJson toMsg decoder
        }


mutateJson :
    { method : String
    , url : String
    , body : Http.Body
    , decoder : Decoder a
    , toMsg : Result Http.Error a -> msg
    }
    -> Cmd msg
mutateJson cfg =
    Http.request
        { method = cfg.method
        , headers = csrfHeaders
        , url = cfg.url
        , body = cfg.body
        , expect = Http.expectJson cfg.toMsg cfg.decoder
        , timeout = Just 30000
        , tracker = Nothing
        }


mutateWhatever :
    { method : String
    , url : String
    , body : Http.Body
    , toMsg : Result Http.Error () -> msg
    }
    -> Cmd msg
mutateWhatever cfg =
    Http.request
        { method = cfg.method
        , headers = csrfHeaders
        , url = cfg.url
        , body = cfg.body
        , expect = Http.expectWhatever cfg.toMsg
        , timeout = Just 30000
        , tracker = Nothing
        }


listOrWrapped : String -> Decoder a -> Decoder (List a)
listOrWrapped fieldName itemDecoder =
    D.oneOf
        [ D.list itemDecoder
        , D.field fieldName (D.list itemDecoder)
        ]


httpErrorToString : Http.Error -> String
httpErrorToString err =
    case err of
        Http.BadUrl url ->
            "Invalid URL: " ++ url

        Http.Timeout ->
            "Request timed out. Please try again."

        Http.NetworkError ->
            "Network error. Check your connection and try again."

        Http.BadStatus code ->
            "Server returned HTTP " ++ String.fromInt code ++ "."

        Http.BadBody msg ->
            "Unexpected server response: " ++ msg



-- BOOTSTRAP & AUTH


getBootstrap : (Result Http.Error Bootstrap -> msg) -> Cmd msg
getBootstrap toMsg =
    getJson "/api/bootstrap" Types.bootstrapDecoder toMsg


devLogin : (Result Http.Error () -> msg) -> Cmd msg
devLogin toMsg =
    mutateWhatever
        { method = "POST"
        , url = "/auth/dev-login"
        , body = Http.emptyBody
        , toMsg = toMsg
        }


logout : (Result Http.Error () -> msg) -> Cmd msg
logout toMsg =
    mutateWhatever
        { method = "POST"
        , url = "/auth/logout"
        , body = Http.emptyBody
        , toMsg = toMsg
        }



-- INPUTS


getInputs : (Result Http.Error (List InputSource) -> msg) -> Cmd msg
getInputs toMsg =
    getJson "/api/inputs" (listOrWrapped "inputs" Types.inputSourceDecoder) toMsg


createInput :
    { name : String
    , provider : String
    , baseUrl : String
    , repo : String
    , branch : String
    , contentGlob : String
    , siteBaseUrl : String
    , token : String
    }
    -> (Result Http.Error InputSource -> msg)
    -> Cmd msg
createInput payload toMsg =
    let
        fields =
            [ ( "name", E.string payload.name )
            , ( "provider", E.string payload.provider )
            , ( "base_url", E.string payload.baseUrl )
            , ( "baseUrl", E.string payload.baseUrl )
            , ( "repo", E.string payload.repo )
            , ( "branch", E.string payload.branch )
            , ( "content_glob", E.string payload.contentGlob )
            , ( "contentGlob", E.string payload.contentGlob )
            , ( "site_base_url", E.string payload.siteBaseUrl )
            , ( "siteBaseUrl", E.string payload.siteBaseUrl )
            ]
                ++ (if String.isEmpty (String.trim payload.token) then
                        []

                    else
                        [ ( "token", E.string (String.trim payload.token) ) ]
                   )
    in
    mutateJson
        { method = "POST"
        , url = "/api/inputs"
        , body = Http.jsonBody (E.object fields)
        , decoder = Types.inputSourceDecoder
        , toMsg = toMsg
        }


deleteInput : String -> (Result Http.Error () -> msg) -> Cmd msg
deleteInput id toMsg =
    mutateWhatever
        { method = "DELETE"
        , url = "/api/inputs/" ++ id
        , body = Http.emptyBody
        , toMsg = toMsg
        }


testInput : String -> (Result Http.Error TestFetchResult -> msg) -> Cmd msg
testInput id toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/inputs/" ++ id ++ "/test"
        , body = Http.emptyBody
        , decoder = Types.testFetchResultDecoder id
        , toMsg = toMsg
        }



-- OUTPUTS


getOutputs : (Result Http.Error (List OutputChannel) -> msg) -> Cmd msg
getOutputs toMsg =
    getJson "/api/outputs" (listOrWrapped "outputs" Types.outputChannelDecoder) toMsg


createOutput :
    { name : String
    , description : String
    , fromEmail : String
    , optin : String
    }
    -> (Result Http.Error OutputChannel -> msg)
    -> Cmd msg
createOutput payload toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/outputs"
        , body =
            Http.jsonBody
                (E.object
                    [ ( "name", E.string payload.name )
                    , ( "description", E.string payload.description )
                    , ( "from_email", E.string payload.fromEmail )
                    , ( "fromEmail", E.string payload.fromEmail )
                    , ( "optin", E.string payload.optin )
                    ]
                )
        , decoder = Types.outputChannelDecoder
        , toMsg = toMsg
        }


deleteOutput : String -> (Result Http.Error () -> msg) -> Cmd msg
deleteOutput id toMsg =
    mutateWhatever
        { method = "DELETE"
        , url = "/api/outputs/" ++ id
        , body = Http.emptyBody
        , toMsg = toMsg
        }



-- ISSUES


getIssues : (Result Http.Error (List Issue) -> msg) -> Cmd msg
getIssues toMsg =
    getJson "/api/issues" (listOrWrapped "issues" Types.issueDecoder) toMsg


createIssue :
    { subject : String
    , bodyMarkdown : String
    , outputIds : List String
    }
    -> (Result Http.Error Issue -> msg)
    -> Cmd msg
createIssue payload toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/issues"
        , body =
            Http.jsonBody
                (E.object
                    [ ( "subject", E.string payload.subject )
                    , ( "body_markdown", E.string payload.bodyMarkdown )
                    , ( "bodyMarkdown", E.string payload.bodyMarkdown )
                    , ( "output_ids", E.list E.string payload.outputIds )
                    , ( "outputIds", E.list E.string payload.outputIds )
                    ]
                )
        , decoder = Types.issueDecoder
        , toMsg = toMsg
        }


updateIssue :
    String
    ->
        { subject : String
        , bodyMarkdown : String
        , outputIds : List String
        }
    -> (Result Http.Error Issue -> msg)
    -> Cmd msg
updateIssue id payload toMsg =
    mutateJson
        { method = "PUT"
        , url = "/api/issues/" ++ id
        , body =
            Http.jsonBody
                (E.object
                    [ ( "subject", E.string payload.subject )
                    , ( "body_markdown", E.string payload.bodyMarkdown )
                    , ( "bodyMarkdown", E.string payload.bodyMarkdown )
                    , ( "output_ids", E.list E.string payload.outputIds )
                    , ( "outputIds", E.list E.string payload.outputIds )
                    ]
                )
        , decoder = Types.issueDecoder
        , toMsg = toMsg
        }


deleteIssue : String -> (Result Http.Error () -> msg) -> Cmd msg
deleteIssue id toMsg =
    mutateWhatever
        { method = "DELETE"
        , url = "/api/issues/" ++ id
        , body = Http.emptyBody
        , toMsg = toMsg
        }


testSendIssue : String -> String -> (Result Http.Error () -> msg) -> Cmd msg
testSendIssue id email toMsg =
    mutateWhatever
        { method = "POST"
        , url = "/api/issues/" ++ id ++ "/test-send"
        , body =
            if String.isEmpty (String.trim email) then
                Http.jsonBody (E.object [])

            else
                Http.jsonBody (E.object [ ( "email", E.string (String.trim email) ) ])
        , toMsg = toMsg
        }


publishIssue : String -> (Result Http.Error Issue -> msg) -> Cmd msg
publishIssue id toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/issues/" ++ id ++ "/publish"
        , body = Http.emptyBody
        , decoder = Types.issueDecoder
        , toMsg = toMsg
        }



-- DIGESTS


getDigests : (Result Http.Error (List DigestRule) -> msg) -> Cmd msg
getDigests toMsg =
    getJson "/api/digests" (listOrWrapped "digests" Types.digestRuleDecoder) toMsg


createDigest :
    { name : String
    , inputIds : List String
    , outputIds : List String
    , filterMode : String
    , upcomingDays : Int
    , cronSchedule : String
    , aiEnabled : Bool
    , aiPrompt : String
    , approvalMode : String
    }
    -> (Result Http.Error DigestRule -> msg)
    -> Cmd msg
createDigest payload toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/digests"
        , body =
            Http.jsonBody
                (E.object
                    [ ( "name", E.string payload.name )
                    , ( "input_ids", E.list E.string payload.inputIds )
                    , ( "inputIds", E.list E.string payload.inputIds )
                    , ( "output_ids", E.list E.string payload.outputIds )
                    , ( "outputIds", E.list E.string payload.outputIds )
                    , ( "filter_mode", E.string payload.filterMode )
                    , ( "filterMode", E.string payload.filterMode )
                    , ( "upcoming_days", E.int payload.upcomingDays )
                    , ( "upcomingDays", E.int payload.upcomingDays )
                    , ( "cron_schedule", E.string payload.cronSchedule )
                    , ( "cronSchedule", E.string payload.cronSchedule )
                    , ( "ai_enabled", E.bool payload.aiEnabled )
                    , ( "aiEnabled", E.bool payload.aiEnabled )
                    , ( "ai_prompt", E.string payload.aiPrompt )
                    , ( "aiPrompt", E.string payload.aiPrompt )
                    , ( "approval_mode", E.string payload.approvalMode )
                    , ( "approvalMode", E.string payload.approvalMode )
                    ]
                )
        , decoder = Types.digestRuleDecoder
        , toMsg = toMsg
        }


deleteDigest : String -> (Result Http.Error () -> msg) -> Cmd msg
deleteDigest id toMsg =
    mutateWhatever
        { method = "DELETE"
        , url = "/api/digests/" ++ id
        , body = Http.emptyBody
        , toMsg = toMsg
        }


dryRunDigest : String -> (Result Http.Error DigestDryRunResult -> msg) -> Cmd msg
dryRunDigest id toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/digests/" ++ id ++ "/dry-run"
        , body = Http.emptyBody
        , decoder = Types.digestDryRunDecoder id
        , toMsg = toMsg
        }



-- PEOPLE (SUBSCRIBERS & TEAM)


getSubscribers : (Result Http.Error (List Subscriber) -> msg) -> Cmd msg
getSubscribers toMsg =
    getJson "/api/people/subscribers" (listOrWrapped "subscribers" Types.subscriberDecoder) toMsg


createSubscriber :
    { email : String
    , name : String
    , outputIds : List String
    }
    -> (Result Http.Error Subscriber -> msg)
    -> Cmd msg
createSubscriber payload toMsg =
    mutateJson
        { method = "POST"
        , url = "/api/people/subscribers"
        , body =
            Http.jsonBody
                (E.object
                    [ ( "email", E.string payload.email )
                    , ( "name", E.string payload.name )
                    , ( "output_ids", E.list E.string payload.outputIds )
                    , ( "outputIds", E.list E.string payload.outputIds )
                    ]
                )
        , decoder = Types.subscriberDecoder
        , toMsg = toMsg
        }


deleteSubscriber : String -> (Result Http.Error () -> msg) -> Cmd msg
deleteSubscriber id toMsg =
    mutateWhatever
        { method = "DELETE"
        , url = "/api/people/subscribers/" ++ id
        , body = Http.emptyBody
        , toMsg = toMsg
        }


getUsers : (Result Http.Error (List TeamUser) -> msg) -> Cmd msg
getUsers toMsg =
    getJson "/api/people/users" (listOrWrapped "users" Types.teamUserDecoder) toMsg


updateUserPermissions : String -> Permissions -> (Result Http.Error TeamUser -> msg) -> Cmd msg
updateUserPermissions userId perms toMsg =
    mutateJson
        { method = "PUT"
        , url = "/api/people/users/" ++ userId ++ "/permissions"
        , body =
            Http.jsonBody
                (E.object
                    [ ( "inputReadIds", E.list E.string perms.inputReadIds )
                    , ( "input_read_ids", E.list E.string perms.inputReadIds )
                    , ( "outputDraftIds", E.list E.string perms.outputDraftIds )
                    , ( "output_draft_ids", E.list E.string perms.outputDraftIds )
                    , ( "outputPublishIds", E.list E.string perms.outputPublishIds )
                    , ( "output_publish_ids", E.list E.string perms.outputPublishIds )
                    ]
                )
        , decoder = Types.teamUserDecoder
        , toMsg = toMsg
        }
