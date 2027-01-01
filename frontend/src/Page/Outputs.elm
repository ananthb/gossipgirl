module Page.Outputs exposing (Model, Msg, init, load, update, view)

{-| Unified Subscribers page: Subscriber Lists with expandable per-list Subscribers,
Delivery Channels, Email Branding, and Embed HTML panels, plus Sender Accounts.
-}

import Api
import Browser.Navigation as Nav
import Html exposing (Html, button, div, form, h2, h3, input, label, option, p, pre, select, span, table, tbody, td, text, th, thead, tr)
import Html.Attributes exposing (checked, class, colspan, disabled, placeholder, required, selected, title, type_, value)
import Html.Events exposing (onCheck, onClick, onInput, onSubmit, stopPropagationOn)
import Http
import Json.Decode as Decode
import Ports
import RemoteData exposing (WebData)
import Types exposing (Bootstrap, OutputChannel, SenderAccount, Subscriber)
import Ui


type ActivePanel
    = PanelNone
    | PanelEdit String
    | PanelSubscribers String
    | PanelChannels String
    | PanelBranding String
    | PanelEmbed String


type alias Model =
    { orgId : String
    , outputs : WebData (List OutputChannel)
    , accounts : WebData (List SenderAccount)
    , listSearch : String
    , activePanel : ActivePanel
    , listSubscribers : WebData (List Subscriber)
    , subSearch : String
    , showAddSub : Bool
    , subEmail : String
    , subWhatsapp : String
    , subName : String
    , savingSub : Bool
    , showForm : Bool
    , name : String
    , description : String
    , fromEmail : String
    , optin : String
    , saving : Bool
    , editName : String
    , editSlug : String
    , editDescription : String
    , editFromName : String
    , editFromEmail : String
    , editReplyTo : String
    , editDoubleOptin : Bool
    , editPublicSignup : Bool
    , savingEdit : Bool
    , editBrandName : String
    , editLogoUrl : String
    , editAccentColor : String
    , editSiteUrl : String
    , editFooterText : String
    , savingBranding : Bool
    , copiedId : Maybe String
    , showAccountForm : Bool
    , acctName : String
    , acctChannel : String
    , acctProvider : String
    , acctAccountId : String
    , acctExternalId : String
    , acctDisplayAddress : String
    , acctWabaId : String
    , acctTemplateName : String
    , acctApiBase : String
    , acctSecret : String
    , savingAccount : Bool
    , editingAccountId : Maybe String
    , editAccountName : String
    , savingAccountEdit : Bool
    , feedback : Maybe ( String, String )
    }


type Msg
    = NoOp
    | ClosePanel
    | SetListSearch String
    | GotOutputs (Result Http.Error (List OutputChannel))
    | GotAccounts (Result Http.Error (List SenderAccount))
    | GotListSubscribers String (Result Http.Error (List Subscriber))
    | SetSubSearch String
    | ToggleAddSub
    | SetSubEmail String
    | SetSubWhatsapp String
    | SetSubName String
    | SubmitAddSub String
    | CreatedSub String (Result Http.Error Subscriber)
    | UnsubscribeFromList String String
    | UnsubscribedFromList String (Result Http.Error ())
    | DeleteSubscriber String String
    | DeletedSubscriber String String (Result Http.Error ())
    | ToggleForm
    | SetName String
    | SetDescription String
    | SetFromEmail String
    | SetOptin String
    | SubmitCreate
    | CreatedOutput (Result Http.Error OutputChannel)
    | ToggleEdit OutputChannel
    | SetEditName String
    | SetEditSlug String
    | SetEditDescription String
    | SetEditFromName String
    | SetEditFromEmail String
    | SetEditReplyTo String
    | SetEditDoubleOptin Bool
    | SetEditPublicSignup Bool
    | SaveEdit String
    | SavedEdit (Result Http.Error OutputChannel)
    | DeleteOutput String
    | DeletedOutput String (Result Http.Error ())
    | ToggleSubscribers String
    | ToggleChannels String
    | ToggleBranding OutputChannel
    | ToggleEmbed String
    | SetEditBrandName String
    | SetEditLogoUrl String
    | SetEditAccentColor String
    | SetEditSiteUrl String
    | SetEditFooterText String
    | SaveBranding String
    | SavedBranding (Result Http.Error OutputChannel)
    | ToggleOutputAccount OutputChannel String
    | UpdatedOutputAccounts String (Result Http.Error (List SenderAccount))
    | CopySnippet String String
    | ToggleAccountForm
    | SetAcctName String
    | SetAcctChannel String
    | SetAcctProvider String
    | SetAcctAccountId String
    | SetAcctExternalId String
    | SetAcctDisplayAddress String
    | SetAcctWabaId String
    | SetAcctTemplateName String
    | SetAcctApiBase String
    | SetAcctSecret String
    | SubmitCreateAccount
    | CreatedAccount (Result Http.Error SenderAccount)
    | StartEditAccount SenderAccount
    | SetEditAccountName String
    | CancelEditAccount
    | SaveEditAccount SenderAccount
    | SavedEditAccount (Result Http.Error SenderAccount)
    | DeleteAccount String
    | DeletedAccount String (Result Http.Error ())
    | ConnectInstagram
    | GotInstagramOAuth (Result Http.Error Types.InstagramOAuthStart)
    | DismissFeedback


init : Model
init =
    { orgId = ""
    , outputs = RemoteData.NotAsked
    , accounts = RemoteData.NotAsked
    , listSearch = ""
    , activePanel = PanelNone
    , listSubscribers = RemoteData.NotAsked
    , subSearch = ""
    , showAddSub = False
    , subEmail = ""
    , subWhatsapp = ""
    , subName = ""
    , savingSub = False
    , showForm = False
    , name = ""
    , description = ""
    , fromEmail = "hello@example.com"
    , optin = "double"
    , saving = False
    , editName = ""
    , editSlug = ""
    , editDescription = ""
    , editFromName = ""
    , editFromEmail = ""
    , editReplyTo = ""
    , editDoubleOptin = True
    , editPublicSignup = True
    , savingEdit = False
    , editBrandName = ""
    , editLogoUrl = ""
    , editAccentColor = ""
    , editSiteUrl = ""
    , editFooterText = ""
    , savingBranding = False
    , copiedId = Nothing
    , showAccountForm = False
    , acctName = ""
    , acctChannel = "email"
    , acctProvider = "cloudflare_email"
    , acctAccountId = ""
    , acctExternalId = ""
    , acctDisplayAddress = ""
    , acctWabaId = ""
    , acctTemplateName = ""
    , acctApiBase = ""
    , acctSecret = ""
    , savingAccount = False
    , editingAccountId = Nothing
    , editAccountName = ""
    , savingAccountEdit = False
    , feedback = Nothing
    }


load : String -> Model -> ( Model, Cmd Msg )
load orgId model =
    ( { model
        | orgId = orgId
        , outputs = RemoteData.Loading
        , accounts = RemoteData.Loading
        , activePanel = PanelNone
        , listSubscribers = RemoteData.NotAsked
      }
    , Cmd.batch
        [ Api.getOutputs orgId GotOutputs
        , Api.getAccounts orgId GotAccounts
        ]
    )


stopClick : Msg -> Html.Attribute Msg
stopClick msg =
    stopPropagationOn "click" (Decode.succeed ( msg, True ))


update : Msg -> Model -> ( Model, Cmd Msg )
update msg model =
    case msg of
        NoOp ->
            ( model, Cmd.none )

        ClosePanel ->
            if model.activePanel == PanelNone then
                ( model, Cmd.none )

            else
                ( { model | activePanel = PanelNone, showAddSub = False }, Cmd.none )

        SetListSearch q ->
            ( { model | listSearch = q }, Cmd.none )

        GotOutputs result ->
            ( { model | outputs = RemoteData.fromResult result }, Cmd.none )

        GotAccounts result ->
            ( { model | accounts = RemoteData.fromResult result }, Cmd.none )

        GotListSubscribers outputId result ->
            case model.activePanel of
                PanelSubscribers activeId ->
                    if activeId == outputId then
                        ( { model | listSubscribers = RemoteData.fromResult result }, Cmd.none )

                    else
                        ( model, Cmd.none )

                _ ->
                    ( model, Cmd.none )

        SetSubSearch q ->
            ( { model | subSearch = q }, Cmd.none )

        ToggleAddSub ->
            ( { model | showAddSub = not model.showAddSub, feedback = Nothing }, Cmd.none )

        SetSubEmail v ->
            ( { model | subEmail = v }, Cmd.none )

        SetSubWhatsapp v ->
            ( { model | subWhatsapp = v }, Cmd.none )

        SetSubName v ->
            ( { model | subName = v }, Cmd.none )

        SubmitAddSub outputId ->
            ( { model | savingSub = True, feedback = Nothing }
            , Api.createSubscriber
                { orgId = model.orgId
                , email = String.trim model.subEmail
                , whatsapp = String.trim model.subWhatsapp
                , name = String.trim model.subName
                , outputIds = [ outputId ]
                }
                (CreatedSub outputId)
            )

        CreatedSub outputId (Ok created) ->
            let
                labelText =
                    if not (String.isEmpty created.email) then
                        created.email

                    else
                        created.whatsapp
            in
            ( { model
                | savingSub = False
                , showAddSub = False
                , subEmail = ""
                , subWhatsapp = ""
                , subName = ""
                , listSubscribers = RemoteData.Loading
                , feedback = Just ( "alert-ok", "Added " ++ labelText ++ "." )
              }
            , Cmd.batch
                [ Api.getSubscribers model.orgId outputId (GotListSubscribers outputId)
                , Api.getOutputs model.orgId GotOutputs
                ]
            )

        CreatedSub _ (Err err) ->
            ( { model | savingSub = False, feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        UnsubscribeFromList subscriberId outputId ->
            ( { model | feedback = Nothing }
            , Api.unsubscribe subscriberId outputId (UnsubscribedFromList outputId)
            )

        UnsubscribedFromList outputId (Ok ()) ->
            ( { model | feedback = Just ( "alert-ok", "Subscriber unsubscribed from this list." ) }
            , Cmd.batch
                [ Api.getSubscribers model.orgId outputId (GotListSubscribers outputId)
                , Api.getOutputs model.orgId GotOutputs
                ]
            )

        UnsubscribedFromList _ (Err err) ->
            ( { model | feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        DeleteSubscriber outputId subscriberId ->
            ( { model | feedback = Nothing }
            , Api.deleteSubscriber subscriberId (DeletedSubscriber outputId subscriberId)
            )

        DeletedSubscriber outputId subscriberId (Ok ()) ->
            ( { model
                | listSubscribers = RemoteData.map (List.filter (\s -> s.id /= subscriberId)) model.listSubscribers
                , feedback = Just ( "alert-ok", "Subscriber deleted." )
              }
            , Api.getOutputs model.orgId GotOutputs
            )

        DeletedSubscriber _ _ (Err err) ->
            ( { model | feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        ToggleForm ->
            ( { model | showForm = not model.showForm, feedback = Nothing }, Cmd.none )

        SetName v ->
            ( { model | name = v }, Cmd.none )

        SetDescription v ->
            ( { model | description = v }, Cmd.none )

        SetFromEmail v ->
            ( { model | fromEmail = v }, Cmd.none )

        SetOptin v ->
            ( { model | optin = v }, Cmd.none )

        SubmitCreate ->
            ( { model | saving = True, feedback = Nothing }
            , Api.createOutput
                { orgId = model.orgId
                , name = String.trim model.name
                , description = String.trim model.description
                , fromEmail = String.trim model.fromEmail
                , optin = model.optin
                }
                CreatedOutput
            )

        CreatedOutput (Ok created) ->
            ( { model
                | outputs = RemoteData.map (\xs -> created :: xs) model.outputs
                , saving = False
                , showForm = False
                , name = ""
                , description = ""
                , feedback = Just ( "alert-ok", "Subscriber list \"" ++ created.name ++ "\" created." )
              }
            , Api.getAccounts model.orgId GotAccounts
            )

        CreatedOutput (Err err) ->
            ( { model
                | saving = False
                , feedback = Just ( "alert-bad", Api.httpErrorToString err )
              }
            , Cmd.none
            )

        ToggleEdit output ->
            if model.activePanel == PanelEdit output.id then
                ( { model | activePanel = PanelNone }, Cmd.none )

            else
                ( { model
                    | activePanel = PanelEdit output.id
                    , editName = output.name
                    , editSlug = output.slug
                    , editDescription = output.description
                    , editFromName = output.fromName
                    , editFromEmail = output.fromEmail
                    , editReplyTo = Maybe.withDefault "" output.replyTo
                    , editDoubleOptin = output.optin == "double"
                    , editPublicSignup = output.publicSignup
                    , feedback = Nothing
                  }
                , Cmd.none
                )

        SetEditName v ->
            ( { model | editName = v }, Cmd.none )

        SetEditSlug v ->
            ( { model | editSlug = v }, Cmd.none )

        SetEditDescription v ->
            ( { model | editDescription = v }, Cmd.none )

        SetEditFromName v ->
            ( { model | editFromName = v }, Cmd.none )

        SetEditFromEmail v ->
            ( { model | editFromEmail = v }, Cmd.none )

        SetEditReplyTo v ->
            ( { model | editReplyTo = v }, Cmd.none )

        SetEditDoubleOptin v ->
            ( { model | editDoubleOptin = v }, Cmd.none )

        SetEditPublicSignup v ->
            ( { model | editPublicSignup = v }, Cmd.none )

        SaveEdit id ->
            ( { model | savingEdit = True, feedback = Nothing }
            , Api.updateOutput id
                { name = String.trim model.editName
                , slug = String.trim model.editSlug
                , description = String.trim model.editDescription
                , fromName = String.trim model.editFromName
                , fromEmail = String.trim model.editFromEmail
                , replyTo = String.trim model.editReplyTo
                , doubleOptin = model.editDoubleOptin
                , publicSignup = model.editPublicSignup
                }
                SavedEdit
            )

        SavedEdit (Ok updated) ->
            let
                replaceOut o =
                    if o.id == updated.id then
                        updated

                    else
                        o
            in
            ( { model
                | outputs = RemoteData.map (List.map replaceOut) model.outputs
                , savingEdit = False
                , activePanel = PanelNone
                , feedback = Just ( "alert-ok", "Updated subscriber list \"" ++ updated.name ++ "\"." )
              }
            , Cmd.none
            )

        SavedEdit (Err err) ->
            ( { model
                | savingEdit = False
                , feedback = Just ( "alert-bad", Api.httpErrorToString err )
              }
            , Cmd.none
            )

        DeleteOutput id ->
            ( { model | feedback = Nothing }
            , Api.deleteOutput id (DeletedOutput id)
            )

        DeletedOutput id (Ok ()) ->
            let
                nextPanel =
                    case model.activePanel of
                        PanelEdit pid ->
                            if pid == id then
                                PanelNone

                            else
                                model.activePanel

                        PanelSubscribers pid ->
                            if pid == id then
                                PanelNone

                            else
                                model.activePanel

                        PanelChannels pid ->
                            if pid == id then
                                PanelNone

                            else
                                model.activePanel

                        PanelBranding pid ->
                            if pid == id then
                                PanelNone

                            else
                                model.activePanel

                        PanelEmbed pid ->
                            if pid == id then
                                PanelNone

                            else
                                model.activePanel

                        PanelNone ->
                            PanelNone
            in
            ( { model
                | outputs = RemoteData.map (List.filter (\o -> o.id /= id)) model.outputs
                , activePanel = nextPanel
                , feedback = Just ( "alert-ok", "Subscriber list deleted." )
              }
            , Cmd.none
            )

        DeletedOutput _ (Err err) ->
            ( { model | feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        ToggleSubscribers id ->
            if model.activePanel == PanelSubscribers id then
                ( { model | activePanel = PanelNone, showAddSub = False }, Cmd.none )

            else
                ( { model
                    | activePanel = PanelSubscribers id
                    , listSubscribers = RemoteData.Loading
                    , subSearch = ""
                    , showAddSub = False
                  }
                , Api.getSubscribers model.orgId id (GotListSubscribers id)
                )

        ToggleChannels id ->
            if model.activePanel == PanelChannels id then
                ( { model | activePanel = PanelNone }, Cmd.none )

            else
                ( { model | activePanel = PanelChannels id }, Cmd.none )

        ToggleBranding output ->
            if model.activePanel == PanelBranding output.id then
                ( { model | activePanel = PanelNone }, Cmd.none )

            else
                ( { model
                    | activePanel = PanelBranding output.id
                    , editBrandName = output.branding.brandName
                    , editLogoUrl = output.branding.logoUrl
                    , editAccentColor = output.branding.accentColor
                    , editSiteUrl = output.branding.siteUrl
                    , editFooterText = output.branding.footerText
                  }
                , Cmd.none
                )

        ToggleEmbed id ->
            if model.activePanel == PanelEmbed id then
                ( { model | activePanel = PanelNone, copiedId = Nothing }, Cmd.none )

            else
                ( { model | activePanel = PanelEmbed id, copiedId = Nothing }, Cmd.none )

        SetEditBrandName v ->
            ( { model | editBrandName = v }, Cmd.none )

        SetEditLogoUrl v ->
            ( { model | editLogoUrl = v }, Cmd.none )

        SetEditAccentColor v ->
            ( { model | editAccentColor = v }, Cmd.none )

        SetEditSiteUrl v ->
            ( { model | editSiteUrl = v }, Cmd.none )

        SetEditFooterText v ->
            ( { model | editFooterText = v }, Cmd.none )

        SaveBranding outputId ->
            ( { model | savingBranding = True, feedback = Nothing }
            , Api.updateOutputBranding outputId
                { brandName = String.trim model.editBrandName
                , logoUrl = String.trim model.editLogoUrl
                , accentColor = String.trim model.editAccentColor
                , siteUrl = String.trim model.editSiteUrl
                , footerText = String.trim model.editFooterText
                }
                SavedBranding
            )

        SavedBranding (Ok updated) ->
            let
                replaceItem o =
                    if o.id == updated.id then
                        updated

                    else
                        o
            in
            ( { model
                | outputs = RemoteData.map (List.map replaceItem) model.outputs
                , savingBranding = False
                , activePanel = PanelNone
                , feedback = Just ( "alert-ok", "Updated branding for \"" ++ updated.name ++ "\"." )
              }
            , Cmd.none
            )

        SavedBranding (Err err) ->
            ( { model
                | savingBranding = False
                , feedback = Just ( "alert-bad", Api.httpErrorToString err )
              }
            , Cmd.none
            )

        ToggleOutputAccount output acctId ->
            let
                nextIds =
                    Ui.toggleMember acctId output.accountIds
            in
            ( { model | feedback = Nothing }
            , Api.setOutputAccounts output.id nextIds (UpdatedOutputAccounts output.id)
            )

        UpdatedOutputAccounts outputId (Ok accts) ->
            let
                acctIds =
                    List.map .id accts

                updateItem o =
                    if o.id == outputId then
                        { o | accounts = accts, accountIds = acctIds }

                    else
                        o
            in
            ( { model
                | outputs = RemoteData.map (List.map updateItem) model.outputs
                , feedback = Just ( "alert-ok", "Updated sender accounts for subscriber list." )
              }
            , Cmd.none
            )

        UpdatedOutputAccounts _ (Err err) ->
            ( { model | feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        CopySnippet id snippet ->
            ( { model | copiedId = Just id }
            , Ports.copyText snippet
            )

        ToggleAccountForm ->
            ( { model | showAccountForm = not model.showAccountForm, feedback = Nothing }, Cmd.none )

        SetAcctName v ->
            ( { model | acctName = v }, Cmd.none )

        SetAcctChannel v ->
            let
                defaultProv =
                    case v of
                        "whatsapp" ->
                            "whatsapp_cloud"

                        "whatsapp_channel" ->
                            "whatsapp_channel"

                        "instagram" ->
                            "instagram_graph"

                        _ ->
                            "cloudflare_email"
            in
            ( { model | acctChannel = v, acctProvider = defaultProv }, Cmd.none )

        SetAcctProvider v ->
            ( { model | acctProvider = v }, Cmd.none )

        SetAcctAccountId v ->
            ( { model | acctAccountId = v }, Cmd.none )

        SetAcctExternalId v ->
            ( { model | acctExternalId = v }, Cmd.none )

        SetAcctDisplayAddress v ->
            ( { model | acctDisplayAddress = v }, Cmd.none )

        SetAcctWabaId v ->
            ( { model | acctWabaId = v }, Cmd.none )

        SetAcctTemplateName v ->
            ( { model | acctTemplateName = v }, Cmd.none )

        SetAcctApiBase v ->
            ( { model | acctApiBase = v }, Cmd.none )

        SetAcctSecret v ->
            ( { model | acctSecret = v }, Cmd.none )

        SubmitCreateAccount ->
            ( { model | savingAccount = True, feedback = Nothing }
            , Api.createAccount
                { orgId = model.orgId
                , name = String.trim model.acctName
                , channel = model.acctChannel
                , provider = model.acctProvider
                , accountId = String.trim model.acctAccountId
                , externalId = String.trim model.acctExternalId
                , displayAddress = String.trim model.acctDisplayAddress
                , wabaId = String.trim model.acctWabaId
                , templateName = String.trim model.acctTemplateName
                , apiBase = String.trim model.acctApiBase
                , secret = String.trim model.acctSecret
                }
                CreatedAccount
            )

        CreatedAccount (Ok created) ->
            ( { model
                | accounts = RemoteData.map (\xs -> created :: xs) model.accounts
                , savingAccount = False
                , showAccountForm = False
                , acctName = ""
                , acctAccountId = ""
                , acctExternalId = ""
                , acctDisplayAddress = ""
                , acctWabaId = ""
                , acctTemplateName = ""
                , acctApiBase = ""
                , acctSecret = ""
                , feedback = Just ( "alert-ok", "Sender account \"" ++ created.name ++ "\" added." )
              }
            , Cmd.none
            )

        CreatedAccount (Err err) ->
            ( { model
                | savingAccount = False
                , feedback = Just ( "alert-bad", Api.httpErrorToString err )
              }
            , Cmd.none
            )

        StartEditAccount acct ->
            ( { model
                | editingAccountId = Just acct.id
                , editAccountName = acct.name
                , feedback = Nothing
              }
            , Cmd.none
            )

        SetEditAccountName v ->
            ( { model | editAccountName = v }, Cmd.none )

        CancelEditAccount ->
            ( { model | editingAccountId = Nothing, editAccountName = "" }, Cmd.none )

        SaveEditAccount acct ->
            let
                trimmed =
                    String.trim model.editAccountName
            in
            if String.isEmpty trimmed then
                ( { model | feedback = Just ( "alert-bad", "Sender name cannot be empty." ) }, Cmd.none )

            else
                ( { model | savingAccountEdit = True, feedback = Nothing }
                , Api.updateAccountName acct trimmed SavedEditAccount
                )

        SavedEditAccount (Ok updated) ->
            let
                replaceAcct a =
                    if a.id == updated.id then
                        updated

                    else
                        a
            in
            ( { model
                | accounts = RemoteData.map (List.map replaceAcct) model.accounts
                , editingAccountId = Nothing
                , editAccountName = ""
                , savingAccountEdit = False
                , feedback = Just ( "alert-ok", "Updated sender name to \"" ++ updated.name ++ "\"." )
              }
            , Api.getOutputs model.orgId GotOutputs
            )

        SavedEditAccount (Err err) ->
            ( { model
                | savingAccountEdit = False
                , feedback = Just ( "alert-bad", Api.httpErrorToString err )
              }
            , Cmd.none
            )

        DeleteAccount id ->
            ( { model | feedback = Nothing }
            , Api.deleteAccount id (DeletedAccount id)
            )

        DeletedAccount id (Ok ()) ->
            ( { model
                | accounts = RemoteData.map (List.filter (\a -> a.id /= id)) model.accounts
                , feedback = Just ( "alert-ok", "Sender account deleted." )
              }
            , Api.getOutputs model.orgId GotOutputs
            )

        DeletedAccount _ (Err err) ->
            ( { model | feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        ConnectInstagram ->
            ( { model | feedback = Nothing }
            , Api.startInstagramOAuth model.orgId GotInstagramOAuth
            )

        GotInstagramOAuth (Ok res) ->
            case res.authUrl of
                Just url ->
                    ( model, Nav.load url )

                Nothing ->
                    ( { model
                        | feedback =
                            Just
                                ( "alert-bad"
                                , "Instagram OAuth is not configured on this instance (set META_APP_ID and META_APP_SECRET)."
                                )
                      }
                    , Cmd.none
                    )

        GotInstagramOAuth (Err err) ->
            ( { model | feedback = Just ( "alert-bad", Api.httpErrorToString err ) }, Cmd.none )

        DismissFeedback ->
            ( { model | feedback = Nothing }, Cmd.none )


channelLabel : String -> String
channelLabel ch =
    case ch of
        "email" ->
            "Email"

        "whatsapp" ->
            "WhatsApp Cloud API"

        "whatsapp_channel" ->
            "WhatsApp Channel"

        other ->
            other


embedOrigin : String -> String
embedOrigin origin =
    let
        trimmed =
            String.trim origin
    in
    if String.isEmpty trimmed then
        "https://news.example.com"

    else if String.endsWith "/" trimmed then
        String.dropRight 1 trimmed

    else
        trimmed


embedSnippet : String -> OutputChannel -> String
embedSnippet origin output =
    let
        base =
            embedOrigin origin
    in
    String.join "\n"
        [ "<form data-site-signup>"
        , "  <input type=\"email\" name=\"email\" required placeholder=\"you@example.com\" />"
        , "  <input type=\"hidden\" name=\"l\" value=\"" ++ output.id ++ "\" />"
        , "  <div data-signup-challenge></div>"
        , "  <button type=\"submit\">Subscribe</button>"
        , "  <p data-signup-status aria-live=\"polite\"></p>"
        , "</form>"
        , "<script src=\"" ++ base ++ "/site-signup.js\" defer></script>"
        ]


view : String -> Bootstrap -> Model -> Html Msg
view origin bootstrap model =
    let
        isAdmin =
            List.member model.orgId bootstrap.permissions.orgAdminIds

        allAccounts =
            RemoteData.withDefault [] model.accounts
    in
    div [ class "page-wrap", onClick ClosePanel ]
        [ Ui.pageHeader
            "Subscribers"
            "Manage your subscriber lists, view and add subscribers per list, and configure channels, branding, and signup embeds."
            (if isAdmin then
                [ button [ type_ "button", class "btn btn-primary", stopClick ToggleForm ]
                    [ text
                        (if model.showForm then
                            "Cancel"

                         else
                            "New Subscriber List"
                        )
                    ]
                ]

             else
                []
            )
        , case model.feedback of
            Just ( variant, message ) ->
                Ui.alertBanner variant message (Just DismissFeedback)

            Nothing ->
                text ""
        , if isAdmin && model.showForm then
            viewCreateForm model

          else
            text ""
        , viewOutputsTable origin isAdmin bootstrap allAccounts model
        , if isAdmin then
            viewAccountsSection bootstrap.whatsappEnabled model

          else
            text ""
        ]


viewCreateForm : Model -> Html Msg
viewCreateForm model =
    div [ class "card", stopClick NoOp ]
        [ h2 [] [ text "New Subscriber List" ]
        , form [ onSubmit SubmitCreate ]
            [ div [ class "form-grid" ]
                [ div [ class "field" ]
                    [ label [] [ text "List Name" ]
                    , input [ class "input", type_ "text", required True, placeholder "Weekly News", value model.name, onInput SetName ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Default From Email" ]
                    , input [ class "input", type_ "email", required True, placeholder "hello@example.com", value model.fromEmail, onInput SetFromEmail ] []
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Opt-in Mode" ]
                    , select [ class "select", onInput SetOptin ]
                        [ option [ value "double", selected (model.optin == "double") ] [ text "Double opt-in (recommended)" ]
                        , option [ value "single", selected (model.optin == "single") ] [ text "Single opt-in" ]
                        ]
                    ]
                , div [ class "field" ]
                    [ label [] [ text "Description" ]
                    , input [ class "input", type_ "text", placeholder "Weekly news and events", value model.description, onInput SetDescription ] []
                    ]
                ]
            , div [ class "form-actions" ]
                [ button [ type_ "button", class "btn", onClick ToggleForm ] [ text "Cancel" ]
                , button [ type_ "submit", class "btn btn-primary", disabled model.saving ]
                    [ text
                        (if model.saving then
                            "Creating…"

                         else
                            "Create Subscriber List"
                        )
                    ]
                ]
            ]
        ]


viewOutputsTable : String -> Bool -> Bootstrap -> List SenderAccount -> Model -> Html Msg
viewOutputsTable origin isAdmin bootstrap allAccounts model =
    case model.outputs of
        RemoteData.NotAsked ->
            Ui.loadingCard "Loading subscriber lists…"

        RemoteData.Loading ->
            Ui.loadingCard "Loading subscriber lists…"

        RemoteData.Failure err ->
            Ui.errorCard (Api.httpErrorToString err)

        RemoteData.Success outputs ->
            let
                q =
                    String.toLower (String.trim model.listSearch)

                filtered =
                    if String.isEmpty q then
                        outputs

                    else
                        List.filter
                            (\o ->
                                String.contains q (String.toLower o.name)
                                    || String.contains q (String.toLower o.slug)
                                    || String.contains q (String.toLower o.description)
                            )
                            outputs
            in
            div [ class "card" ]
                [ if List.isEmpty outputs then
                    Ui.emptyState "Create a subscriber list to collect subscribers and send campaigns."

                  else
                    div []
                        [ div [ class "filter-bar", Html.Attributes.style "margin-bottom" "14px", stopClick NoOp ]
                            [ input
                                [ class "input filter-input"
                                , type_ "search"
                                , placeholder "Filter subscriber lists…"
                                , value model.listSearch
                                , onInput SetListSearch
                                ]
                                []
                            , span [ class "muted small" ]
                                [ text (String.fromInt (List.length filtered) ++ " of " ++ String.fromInt (List.length outputs) ++ " lists") ]
                            ]
                        , if List.isEmpty filtered then
                            Ui.emptyState "No subscriber lists match your filter."

                          else
                            div [ class "table-wrap" ]
                                [ table []
                                    [ thead []
                                        [ tr []
                                            [ th [] [ text "Subscriber List" ]
                                            , th [] [ text "Channels" ]
                                            , th [] [ text "Opt-in" ]
                                            , th [] [ text "Subscribers" ]
                                            , th [] [ text "Actions" ]
                                            ]
                                        ]
                                    , tbody [] (List.concatMap (viewOutputRows origin isAdmin bootstrap allAccounts model) filtered)
                                    ]
                                ]
                        ]
                ]


viewOutputRows : String -> Bool -> Bootstrap -> List SenderAccount -> Model -> OutputChannel -> List (Html Msg)
viewOutputRows origin isAdmin bootstrap allAccounts model item =
    let
        isEditOpen =
            model.activePanel == PanelEdit item.id

        isSubsOpen =
            model.activePanel == PanelSubscribers item.id

        isChannelsOpen =
            model.activePanel == PanelChannels item.id

        isBrandingOpen =
            model.activePanel == PanelBranding item.id

        isEmbedOpen =
            model.activePanel == PanelEmbed item.id

        canManageSubs =
            isAdmin || List.member item.id bootstrap.permissions.subscriberManageIds

        subCount =
            item.subscriberCount |> Maybe.map String.fromInt |> Maybe.withDefault "0"

        btnClass active =
            if active then
                "btn btn-sm btn-selected"

            else
                "btn btn-sm"
    in
    tr []
        [ td []
            [ div []
                [ text item.name
                , if String.isEmpty item.slug then
                    text ""

                  else
                    span [ class "mono small muted", Html.Attributes.style "margin-left" "8px" ] [ text item.slug ]
                ]
            , if String.isEmpty item.description then
                text ""

              else
                p [ class "muted small" ] [ text item.description ]
            ]
        , td []
            [ if List.isEmpty item.accounts then
                div [ class "channel-pills" ]
                    [ span [ class "channel-pill" ]
                        [ span [ class "channel-dot" ] []
                        , span [ class "channel-pill-addr" ] [ text item.fromEmail ]
                        ]
                    ]

              else
                div [ class "channel-pills" ]
                    (List.map
                        (\a ->
                            span [ class "channel-pill" ]
                                [ span [ class "channel-dot" ] []
                                , span [ class "channel-pill-kind" ] [ text (channelLabel a.channel) ]
                                , span [ class "channel-pill-addr" ]
                                    [ text
                                        (if String.isEmpty a.displayAddress then
                                            a.externalId

                                         else
                                            a.displayAddress
                                        )
                                    ]
                                ]
                        )
                        item.accounts
                    )
            ]
        , td [] [ Ui.badge "" item.optin ]
        , td []
            [ if canManageSubs then
                button
                    [ type_ "button"
                    , class (btnClass isSubsOpen)
                    , stopClick (ToggleSubscribers item.id)
                    ]
                    [ text (subCount ++ " subscribers") ]

              else
                span [ class "mono" ] [ text subCount ]
            ]
        , td []
            [ div [ class "row-actions" ]
                [ if isAdmin then
                    button [ type_ "button", class (btnClass isEditOpen), stopClick (ToggleEdit item) ]
                        [ text "Edit" ]

                  else
                    text ""
                , if isAdmin then
                    button [ type_ "button", class (btnClass isChannelsOpen), stopClick (ToggleChannels item.id) ]
                        [ text "Channels" ]

                  else
                    text ""
                , if isAdmin then
                    button [ type_ "button", class (btnClass isBrandingOpen), stopClick (ToggleBranding item) ]
                        [ text "Branding" ]

                  else
                    text ""
                , button [ type_ "button", class (btnClass isEmbedOpen), stopClick (ToggleEmbed item.id) ]
                    [ text "Embed HTML" ]
                , if isAdmin then
                    button [ type_ "button", class "btn btn-sm btn-danger", stopClick (DeleteOutput item.id) ] [ text "Delete" ]

                  else
                    text ""
                ]
            ]
        ]
        :: (if isAdmin && isEditOpen then
                [ viewEditDetailRow item model ]

            else if canManageSubs && isSubsOpen then
                [ viewSubscribersDetailRow isAdmin bootstrap.whatsappEnabled item model ]

            else if isAdmin && isChannelsOpen then
                [ viewChannelsDetailRow allAccounts item ]

            else if isAdmin && isBrandingOpen then
                [ viewBrandingDetailRow item model ]

            else if isEmbedOpen then
                [ viewEmbedDetailRow origin item model ]

            else
                []
           )


viewEditDetailRow : OutputChannel -> Model -> Html Msg
viewEditDetailRow item model =
    tr [ class "detail-row" ]
        [ td [ colspan 5 ]
            [ div [ class "detail-panel", stopClick NoOp ]
                [ div [ class "detail-panel-header" ]
                    [ div []
                        [ h3 [] [ text ("Edit List · " ++ item.name) ]
                        , p [ class "muted small" ] [ text "Update list settings, sender metadata, and signup behavior." ]
                        ]
                    , button [ type_ "button", class "detail-panel-close", title "Close", onClick ClosePanel ] [ text "×" ]
                    ]
                , form [ onSubmit (SaveEdit item.id) ]
                    [ div [ class "form-grid" ]
                        [ div [ class "field" ]
                            [ label [] [ text "List Name" ]
                            , input [ class "input", type_ "text", required True, value model.editName, onInput SetEditName ] []
                            ]
                        , div [ class "field" ]
                            [ label [] [ text "Slug" ]
                            , input [ class "input mono", type_ "text", placeholder "weekly-news", value model.editSlug, onInput SetEditSlug ] []
                            ]
                        , div [ class "field field-full" ]
                            [ label [] [ text "Description" ]
                            , input [ class "input", type_ "text", placeholder "Weekly news and events", value model.editDescription, onInput SetEditDescription ] []
                            ]
                        , div [ class "field" ]
                            [ label [] [ text "From Name" ]
                            , input [ class "input", type_ "text", placeholder "Editorial Team", value model.editFromName, onInput SetEditFromName ] []
                            ]
                        , div [ class "field" ]
                            [ label [] [ text "From Email" ]
                            , input [ class "input", type_ "email", required True, placeholder "hello@example.com", value model.editFromEmail, onInput SetEditFromEmail ] []
                            ]
                        , div [ class "field" ]
                            [ label [] [ text "Reply-To Email (optional)" ]
                            , input [ class "input", type_ "email", placeholder "replies@example.com", value model.editReplyTo, onInput SetEditReplyTo ] []
                            ]
                        , div [ class "field field-full" ]
                            [ div [ class "check-group" ]
                                [ label [ class "check-label" ]
                                    [ input [ type_ "checkbox", checked model.editDoubleOptin, onCheck SetEditDoubleOptin ] []
                                    , span [] [ text "Require double opt-in confirmation" ]
                                    ]
                                , label [ class "check-label" ]
                                    [ input [ type_ "checkbox", checked model.editPublicSignup, onCheck SetEditPublicSignup ] []
                                    , span [] [ text "Allow public signup form" ]
                                    ]
                                ]
                            ]
                        ]
                    , div [ class "form-actions" ]
                        [ button [ type_ "button", class "btn btn-sm", onClick ClosePanel ] [ text "Cancel" ]
                        , button [ type_ "submit", class "btn btn-sm btn-primary", disabled model.savingEdit ]
                            [ text
                                (if model.savingEdit then
                                    "Saving…"

                                 else
                                    "Save Changes"
                                )
                            ]
                        ]
                    ]
                ]
            ]
        ]


viewSubscribersDetailRow : Bool -> Bool -> OutputChannel -> Model -> Html Msg
viewSubscribersDetailRow isAdmin whatsappEnabled item model =
    tr [ class "detail-row" ]
        [ td [ colspan 5 ]
            [ div [ class "detail-panel", stopClick NoOp ]
                [ div [ class "detail-panel-header" ]
                    [ div []
                        [ h3 [] [ text ("Subscribers in " ++ item.name) ]
                        , p [ class "muted small" ] [ text "People subscribed to this list." ]
                        ]
                    , div [ class "row-actions" ]
                        [ button [ type_ "button", class "btn btn-sm btn-primary", onClick ToggleAddSub ]
                            [ text
                                (if model.showAddSub then
                                    "Cancel"

                                 else
                                    "Add Subscriber"
                                )
                            ]
                        , button [ type_ "button", class "detail-panel-close", title "Close", onClick ClosePanel ] [ text "×" ]
                        ]
                    ]
                , if model.showAddSub then
                    form [ onSubmit (SubmitAddSub item.id) ]
                        [ div [ class "form-grid" ]
                            [ div [ class "field" ]
                                [ label []
                                    [ text
                                        (if whatsappEnabled then
                                            "Email (optional if WhatsApp set)"

                                         else
                                            "Email"
                                        )
                                    ]
                                , input [ class "input", type_ "email", required (not whatsappEnabled), placeholder "reader@example.com", value model.subEmail, onInput SetSubEmail ] []
                                ]
                            , if whatsappEnabled then
                                div [ class "field" ]
                                    [ label [] [ text "WhatsApp (optional, E.164)" ]
                                    , input [ class "input", type_ "tel", placeholder "+919876543210", value model.subWhatsapp, onInput SetSubWhatsapp ] []
                                    ]

                              else
                                text ""
                            , div [ class "field" ]
                                [ label [] [ text "Name (optional)" ]
                                , input [ class "input", type_ "text", placeholder "Alex Reader", value model.subName, onInput SetSubName ] []
                                ]
                            ]
                        , div [ class "form-actions" ]
                            [ button [ type_ "button", class "btn btn-sm", onClick ToggleAddSub ] [ text "Cancel" ]
                            , button
                                [ type_ "submit"
                                , class "btn btn-sm btn-primary"
                                , disabled
                                    (model.savingSub
                                        || (String.isEmpty (String.trim model.subEmail) && String.isEmpty (String.trim model.subWhatsapp))
                                    )
                                ]
                                [ text
                                    (if model.savingSub then
                                        "Adding…"

                                     else
                                        "Add to " ++ item.name
                                    )
                                ]
                            ]
                        ]

                  else
                    text ""
                , case model.listSubscribers of
                    RemoteData.NotAsked ->
                        p [ class "muted small" ] [ text "Loading subscribers…" ]

                    RemoteData.Loading ->
                        p [ class "muted small" ] [ text "Loading subscribers…" ]

                    RemoteData.Failure err ->
                        Ui.errorCard (Api.httpErrorToString err)

                    RemoteData.Success subs ->
                        let
                            q =
                                String.toLower (String.trim model.subSearch)

                            filtered =
                                if String.isEmpty q then
                                    subs

                                else
                                    List.filter
                                        (\s ->
                                            String.contains q (String.toLower s.email)
                                                || String.contains q (String.toLower s.name)
                                                || String.contains q (String.toLower s.whatsapp)
                                        )
                                        subs
                        in
                        if List.isEmpty subs then
                            Ui.emptyState "No subscribers on this list yet."

                        else
                            div []
                                [ div [ class "filter-bar", Html.Attributes.style "margin-bottom" "12px" ]
                                    [ input
                                        [ class "input filter-input"
                                        , type_ "search"
                                        , placeholder "Filter by email or name…"
                                        , value model.subSearch
                                        , onInput SetSubSearch
                                        ]
                                        []
                                    , span [ class "muted small" ]
                                        [ text (String.fromInt (List.length filtered) ++ " of " ++ String.fromInt (List.length subs) ++ " subscribers") ]
                                    ]
                                , if List.isEmpty filtered then
                                    Ui.emptyState "No subscribers match your filter."

                                  else
                                    div [ class "table-wrap" ]
                                        [ table []
                                            [ thead []
                                                [ tr []
                                                    [ th [] [ text "Contact" ]
                                                    , th [] [ text "Name" ]
                                                    , th [] [ text "List Status" ]
                                                    , th [] [ text "Actions" ]
                                                    ]
                                                ]
                                            , tbody []
                                                (List.map
                                                    (\s ->
                                                        let
                                                            listSubStatus =
                                                                s.subscriptions
                                                                    |> List.filter (\m -> m.outputId == item.id)
                                                                    |> List.head
                                                                    |> Maybe.map .status
                                                                    |> Maybe.withDefault "confirmed"
                                                        in
                                                        tr []
                                                            [ td [ class "mono small" ]
                                                                [ if not (String.isEmpty s.email) then
                                                                    div [] [ text s.email ]

                                                                  else
                                                                    text ""
                                                                , if not (String.isEmpty s.whatsapp) then
                                                                    div [ class "muted" ] [ text ("WA: " ++ s.whatsapp) ]

                                                                  else
                                                                    text ""
                                                                ]
                                                            , td [] [ text s.name ]
                                                            , td []
                                                                [ Ui.badge
                                                                    (if listSubStatus == "confirmed" then
                                                                        "badge-ok"

                                                                     else
                                                                        "badge-warn"
                                                                    )
                                                                    listSubStatus
                                                                ]
                                                            , td []
                                                                [ div [ class "row-actions" ]
                                                                    ([ if listSubStatus /= "unsubscribed" then
                                                                        button
                                                                            [ type_ "button"
                                                                            , class "btn btn-sm"
                                                                            , onClick (UnsubscribeFromList s.id item.id)
                                                                            ]
                                                                            [ text "Unsubscribe" ]

                                                                       else
                                                                        text ""
                                                                     ]
                                                                        ++ (if isAdmin then
                                                                                [ button
                                                                                    [ type_ "button"
                                                                                    , class "btn btn-sm btn-danger"
                                                                                    , onClick (DeleteSubscriber item.id s.id)
                                                                                    ]
                                                                                    [ text "Delete" ]
                                                                                ]

                                                                            else
                                                                                []
                                                                           )
                                                                    )
                                                                ]
                                                            ]
                                                    )
                                                    filtered
                                                )
                                            ]
                                        ]
                                ]
                ]
            ]
        ]


viewChannelsDetailRow : List SenderAccount -> OutputChannel -> Html Msg
viewChannelsDetailRow allAccounts item =
    tr [ class "detail-row" ]
        [ td [ colspan 5 ]
            [ div [ class "detail-panel", stopClick NoOp ]
                [ div [ class "detail-panel-header" ]
                    [ h3 [] [ text ("Delivery channels for " ++ item.name) ]
                    , button [ type_ "button", class "detail-panel-close", title "Close", onClick ClosePanel ] [ text "×" ]
                    ]
                , if List.isEmpty allAccounts then
                    p [ class "muted small" ] [ text "Add a Sender Account below to attach it to this subscriber list." ]

                  else
                    div [ class "check-group" ]
                        (List.map
                            (\acct ->
                                label [ class "check-label" ]
                                    [ input
                                        [ type_ "checkbox"
                                        , checked (List.member acct.id item.accountIds)
                                        , onCheck (\_ -> ToggleOutputAccount item acct.id)
                                        ]
                                        []
                                    , span [] [ text (acct.name ++ " (" ++ channelLabel acct.channel ++ " · " ++ acct.displayAddress ++ ")") ]
                                    ]
                            )
                            allAccounts
                        )
                ]
            ]
        ]


viewBrandingDetailRow : OutputChannel -> Model -> Html Msg
viewBrandingDetailRow item model =
    tr [ class "detail-row" ]
        [ td [ colspan 5 ]
            [ div [ class "detail-panel", stopClick NoOp ]
                [ div [ class "detail-panel-header" ]
                    [ h3 [] [ text ("Email branding for " ++ item.name) ]
                    , button [ type_ "button", class "detail-panel-close", title "Close", onClick ClosePanel ] [ text "×" ]
                    ]
                , form [ onSubmit (SaveBranding item.id) ]
                    [ div [ class "form-grid" ]
                        [ div [ class "field" ]
                            [ label [] [ text "Brand Name" ]
                            , input [ class "input", type_ "text", placeholder "Lila Arts Centre", value model.editBrandName, onInput SetEditBrandName ] []
                            ]
                        , div [ class "field" ]
                            [ label [] [ text "Accent Color (hex)" ]
                            , input [ class "input", type_ "text", placeholder "#b83b2a", value model.editAccentColor, onInput SetEditAccentColor ] []
                            ]
                        , div [ class "field" ]
                            [ label [] [ text "Logo URL (optional)" ]
                            , input [ class "input", type_ "url", placeholder "https://example.com/logo.png", value model.editLogoUrl, onInput SetEditLogoUrl ] []
                            ]
                        , div [ class "field" ]
                            [ label [] [ text "Site URL (optional)" ]
                            , input [ class "input", type_ "url", placeholder "https://example.com", value model.editSiteUrl, onInput SetEditSiteUrl ] []
                            ]
                        , div [ class "field field-full" ]
                            [ label [] [ text "Footer Text (optional)" ]
                            , input [ class "input", type_ "text", placeholder "Address or note shown above Manage/Unsubscribe links", value model.editFooterText, onInput SetEditFooterText ] []
                            ]
                        ]
                    , div [ class "form-actions" ]
                        [ button [ type_ "button", class "btn btn-sm", onClick ClosePanel ] [ text "Cancel" ]
                        , button [ type_ "submit", class "btn btn-sm btn-primary", disabled model.savingBranding ]
                            [ text
                                (if model.savingBranding then
                                    "Saving…"

                                 else
                                    "Save Branding"
                                )
                            ]
                        ]
                    ]
                ]
            ]
        ]


viewEmbedDetailRow : String -> OutputChannel -> Model -> Html Msg
viewEmbedDetailRow origin item model =
    let
        snippet =
            embedSnippet origin item

        isCopied =
            model.copiedId == Just item.id
    in
    tr [ class "detail-row" ]
        [ td [ colspan 5 ]
            [ div [ class "detail-panel", stopClick NoOp ]
                [ div [ class "detail-panel-header" ]
                    [ div []
                        [ h3 [] [ text ("Signup embed for " ++ item.name) ]
                        , p [ class "small muted" ] [ text ("Paste this form into your site — it connects directly to " ++ embedOrigin origin ++ ".") ]
                        ]
                    , div [ class "row-actions" ]
                        [ button [ type_ "button", class "btn btn-sm btn-primary", onClick (CopySnippet item.id snippet) ]
                            [ text
                                (if isCopied then
                                    "Copied!"

                                 else
                                    "Copy Snippet"
                                )
                            ]
                        , button [ type_ "button", class "detail-panel-close", title "Close", onClick ClosePanel ] [ text "×" ]
                        ]
                    ]
                , pre [ class "code-box" ] [ text snippet ]
                ]
            ]
        ]


viewAccountsSection : Bool -> Model -> Html Msg
viewAccountsSection whatsappEnabled model =
    div [ class "card", stopClick NoOp ]
        [ div [ class "card-header" ]
            [ div []
                [ h2 [] [ text "Sender Accounts" ]
                , p [ class "muted small" ]
                    [ text
                        (if whatsappEnabled then
                            "Configure Email, Instagram Business, WhatsApp Cloud API, and WhatsApp Channel accounts, then attach them to any Subscriber List."

                         else
                            "Configure Email and Instagram Business sender accounts, then attach them to any Subscriber List."
                        )
                    ]
                ]
            , div [ class "row-actions" ]
                [ button [ type_ "button", class "btn", onClick ConnectInstagram ]
                    [ text "Connect Instagram" ]
                , button [ type_ "button", class "btn btn-primary", onClick ToggleAccountForm ]
                    [ text
                        (if model.showAccountForm then
                            "Cancel"

                         else
                            "Add Sender Account"
                        )
                    ]
                ]
            ]
        , if model.showAccountForm then
            viewAccountForm whatsappEnabled model

          else
            text ""
        , case model.accounts of
            RemoteData.NotAsked ->
                text ""

            RemoteData.Loading ->
                p [ class "muted small" ] [ text "Loading sender accounts…" ]

            RemoteData.Failure err ->
                Ui.errorCard (Api.httpErrorToString err)

            RemoteData.Success accts ->
                if List.isEmpty accts then
                    Ui.emptyState "No sender accounts yet."

                else
                    div [ class "table-wrap" ]
                        [ table []
                            [ thead []
                                [ tr []
                                    [ th [] [ text "Name" ]
                                    , th [] [ text "Channel" ]
                                    , th [] [ text "Address / ID" ]
                                    , th [] [ text "Mode" ]
                                    , th [] [ text "Actions" ]
                                    ]
                                ]
                            , tbody []
                                (List.map
                                    (\a ->
                                        let
                                            isEditing =
                                                model.editingAccountId == Just a.id
                                        in
                                        tr []
                                            [ td []
                                                [ if isEditing then
                                                    form [ onSubmit (SaveEditAccount a) ]
                                                        [ input
                                                            [ class "input filter-input"
                                                            , type_ "text"
                                                            , required True
                                                            , value model.editAccountName
                                                            , onInput SetEditAccountName
                                                            ]
                                                            []
                                                        ]

                                                  else
                                                    text a.name
                                                ]
                                            , td []
                                                [ Ui.badge ""
                                                    (if a.provider == "cloudflare_api" then
                                                        "Email (CF API)"

                                                     else
                                                        channelLabel a.channel
                                                    )
                                                ]
                                            , td [ class "mono small" ]
                                                [ text
                                                    (if String.isEmpty a.displayAddress then
                                                        a.externalId

                                                     else
                                                        a.displayAddress
                                                    )
                                                ]
                                            , td [] [ Ui.badge "" a.deliveryMode ]
                                            , td []
                                                [ div [ class "row-actions" ]
                                                    (if isEditing then
                                                        [ button
                                                            [ type_ "button"
                                                            , class "btn btn-sm btn-primary"
                                                            , disabled (model.savingAccountEdit || String.isEmpty (String.trim model.editAccountName))
                                                            , onClick (SaveEditAccount a)
                                                            ]
                                                            [ text
                                                                (if model.savingAccountEdit then
                                                                    "Saving…"

                                                                 else
                                                                    "Save"
                                                                )
                                                            ]
                                                        , button [ type_ "button", class "btn btn-sm", onClick CancelEditAccount ] [ text "Cancel" ]
                                                        ]

                                                     else
                                                        [ button [ type_ "button", class "btn btn-sm", onClick (StartEditAccount a) ] [ text "Edit" ]
                                                        , button [ type_ "button", class "btn btn-sm btn-danger", onClick (DeleteAccount a.id) ] [ text "Delete" ]
                                                        ]
                                                    )
                                                ]
                                            ]
                                    )
                                    accts
                                )
                            ]
                        ]
        ]


viewAccountForm : Bool -> Model -> Html Msg
viewAccountForm whatsappEnabled model =
    form [ onSubmit SubmitCreateAccount, Html.Attributes.style "margin-bottom" "16px" ]
        [ div [ class "form-grid" ]
            [ div [ class "field" ]
                [ label [] [ text "Account Name" ]
                , input [ class "input", type_ "text", required True, placeholder "Newsletter Sender", value model.acctName, onInput SetAcctName ] []
                ]
            , div [ class "field" ]
                [ label [] [ text "Channel" ]
                , select [ class "select", onInput SetAcctChannel ]
                    (option [ value "email", selected (model.acctChannel == "email") ] [ text "Email (Cloudflare Email Service)" ]
                        :: option [ value "instagram", selected (model.acctChannel == "instagram") ] [ text "Instagram Business (Meta Graph API)" ]
                        :: (if whatsappEnabled then
                                [ option [ value "whatsapp", selected (model.acctChannel == "whatsapp") ] [ text "WhatsApp Cloud API (1:1 subscribers)" ]
                                , option [ value "whatsapp_channel", selected (model.acctChannel == "whatsapp_channel") ] [ text "WhatsApp Channel (broadcast)" ]
                                ]

                            else
                                []
                           )
                    )
                ]
            , div [ class "field" ]
                [ label []
                    [ text
                        (case model.acctChannel of
                            "email" ->
                                "From Email"

                            "whatsapp" ->
                                "Display Phone Number"

                            "instagram" ->
                                "Instagram @handle"

                            _ ->
                                "Channel Name / Invite URL"
                        )
                    ]
                , input
                    [ class "input"
                    , type_ "text"
                    , required (model.acctChannel == "email")
                    , placeholder
                        (case model.acctChannel of
                            "email" ->
                                "news@example.com"

                            "whatsapp" ->
                                "+91 98765 43210"

                            "instagram" ->
                                "@yourhandle"

                            _ ->
                                "Events Updates Channel"
                        )
                    , value model.acctDisplayAddress
                    , onInput SetAcctDisplayAddress
                    ]
                    []
                ]
            , if model.acctChannel == "email" then
                div [ class "field" ]
                    [ label [] [ text "Email Transport" ]
                    , select [ class "select", onInput SetAcctProvider ]
                        [ option [ value "cloudflare_email", selected (model.acctProvider /= "cloudflare_api") ] [ text "Built-in Cloudflare Email Binding" ]
                        , option [ value "cloudflare_api", selected (model.acctProvider == "cloudflare_api") ] [ text "BYO Cloudflare Account (Email Sending API)" ]
                        ]
                    ]

              else
                text ""
            , if model.acctChannel == "email" && model.acctProvider == "cloudflare_api" then
                div [ class "field" ]
                    [ label [] [ text "Cloudflare Account ID" ]
                    , input [ class "input", type_ "text", required True, placeholder "32-char Cloudflare Account ID", value model.acctAccountId, onInput SetAcctAccountId ] []
                    ]

              else
                text ""
            , if model.acctChannel == "email" && model.acctProvider == "cloudflare_api" then
                div [ class "field" ]
                    [ label [] [ text "Cloudflare API Token (Email Sending Write, encrypted)" ]
                    , input [ class "input", type_ "password", required True, placeholder "Cloudflare scoped API token", value model.acctSecret, onInput SetAcctSecret ] []
                    ]

              else
                text ""
            , if model.acctChannel /= "email" then
                div [ class "field" ]
                    [ label []
                        [ text
                            (if model.acctChannel == "whatsapp" then
                                "Meta Phone Number ID"

                             else if model.acctChannel == "instagram" then
                                "Instagram Business User ID"

                             else
                                "WhatsApp Channel ID"
                            )
                        ]
                    , input [ class "input", type_ "text", required True, placeholder "123456789012345", value model.acctExternalId, onInput SetAcctExternalId ] []
                    ]

              else
                text ""
            , if model.acctChannel == "whatsapp" then
                div [ class "field" ]
                    [ label [] [ text "WABA ID (optional)" ]
                    , input [ class "input", type_ "text", placeholder "WhatsApp Business Account ID", value model.acctWabaId, onInput SetAcctWabaId ] []
                    ]

              else
                text ""
            , if model.acctChannel == "whatsapp" then
                div [ class "field" ]
                    [ label [] [ text "Default Template Name (optional)" ]
                    , input [ class "input", type_ "text", placeholder "weekly_digest", value model.acctTemplateName, onInput SetAcctTemplateName ] []
                    ]

              else
                text ""
            , if model.acctChannel == "whatsapp_channel" then
                div [ class "field" ]
                    [ label [] [ text "Channel API Base URL" ]
                    , input [ class "input", type_ "url", placeholder "https://wa-gateway.example.com/api", value model.acctApiBase, onInput SetAcctApiBase ] []
                    ]

              else
                text ""
            , if model.acctChannel /= "email" then
                div [ class "field" ]
                    [ label [] [ text "Access Token (encrypted; optional if platform token is set)" ]
                    , input [ class "input", type_ "password", placeholder "EAA...", value model.acctSecret, onInput SetAcctSecret ] []
                    ]

              else
                text ""
            ]
        , div [ class "form-actions" ]
            [ button [ type_ "button", class "btn", onClick ToggleAccountForm ] [ text "Cancel" ]
            , button [ type_ "submit", class "btn btn-primary", disabled model.savingAccount ]
                [ text
                    (if model.savingAccount then
                        "Saving…"

                     else
                        "Save Account"
                    )
                ]
            ]
        ]
